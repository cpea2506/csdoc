//! Generates usage examples for items that have no official example.
//!
//! Examples are derived from the real signature: arguments get sensible
//! literal values (`int index = 0;`, `string path = "example.txt";`,
//! `IEnumerable<int> source = [1, 2, 3];`, lambdas for delegates). Values we
//! cannot construct sensibly become parameters of a wrapping `Example` method,
//! so the snippet stays valid C# instead of inventing an API.
//! Generic type parameters are substituted (`TKey` -> `string`, others -> `int`,
//! or `string` when constrained to `class`).

use crate::ecma::{EcmaMember, EcmaType};
use crate::highlight::KEYWORDS;
use crate::kind::{MemberKind, TypeKind};
use crate::model::{self, Model};
use crate::sig;
use std::cell::RefCell;
use std::collections::BTreeSet;
use std::fmt::Write as _;

#[derive(Default)]
struct Builder {
    usings: BTreeSet<&'static str>,
    params: Vec<(String, String)>,
    lines: Vec<String>,
    names: BTreeSet<String>,
    /// Generic wrapper: (type parameter list, where clauses).
    generic: Option<(String, String)>,
}

impl Builder {
    /// Declare `name` of type `csharp_type`: as a local when `initial_value` is given, otherwise as a method parameter.
    fn declare(&mut self, csharp_type: &str, name: &str, value: Option<String>) {
        self.names.insert(name.to_string());

        match value {
            Some(initial_value) => self
                .lines
                .push(format!("{csharp_type} {name} = {initial_value};")),
            None => self
                .params
                .push((csharp_type.to_string(), name.to_string())),
        }
    }

    fn unique(&self, base: &str) -> String {
        if !self.names.contains(base) {
            return base.to_string();
        }
        let mut suffix = 2;

        loop {
            let candidate = format!("{base}{suffix}");

            if !self.names.contains(&candidate) {
                return candidate;
            }

            suffix += 1;
        }
    }

    /// Turn the collected lines into a whole program in the style of the .NET docs: using
    /// directives, a namespace, a named class and a `Main` method. Returns `None` when the code
    /// needs input we cannot invent (method parameters, generic wrappers) or prints nothing,
    /// because an example without output teaches little and cannot be checked.
    fn finish(self, extra: BTreeSet<String>, class_name: &str) -> Option<String> {
        if !self.params.is_empty() || self.generic.is_some() {
            return None;
        }

        let source = self.lines.join("\n");

        if !source.contains("Console.Write") {
            return None;
        }

        let mut usings: BTreeSet<String> = self
            .usings
            .iter()
            .map(std::string::ToString::to_string)
            .collect();

        usings.extend(extra.into_iter().filter(|namespace| !namespace.is_empty()));
        usings.insert("System".to_string());

        let is_async = source.contains("await ");

        if is_async {
            usings.insert("System.Threading.Tasks".to_string());
        }

        let parts = split_program(&source);
        let mut output = String::new();

        for namespace in &usings {
            let _ = writeln!(output, "using {namespace};");
        }

        let _ = write!(
            output,
            "\nnamespace Examples;\n\npublic class {class_name}\n{{\n"
        );

        for method in &parts.methods {
            output.push_str(&indent(method, 1));
            output.push_str("\n\n");
        }

        let main_type = if is_async { "async Task" } else { "void" };

        let _ = write!(output, "    public static {main_type} Main()\n    {{\n");
        output.push_str(&indent(&parts.statements, 2));
        output.push_str("\n    }\n}");

        for declaration in &parts.types {
            output.push_str("\n\n");
            output.push_str(declaration);
        }

        Some(output)
    }
}

/// The pieces of a block that was written as top-level statements.
struct ProgramParts {
    statements: String,
    methods: Vec<String>,
    types: Vec<String>,
}

/// Sort the blank-line separated chunks of a block: type declarations go after the program
/// class, `static` methods go inside it, and everything else is the body of `Main`.
fn split_program(source: &str) -> ProgramParts {
    let mut statements = Vec::new();
    let mut methods = Vec::new();
    let mut types = Vec::new();

    for chunk in source.split("\n\n") {
        let declaration = chunk
            .lines()
            .find(|line| !line.trim_start().starts_with('['))
            .unwrap_or("")
            .trim_start();

        let is_type = [
            "class ",
            "partial class ",
            "static class ",
            "record ",
            "enum ",
            "struct ",
        ]
        .iter()
        .any(|keyword| declaration.starts_with(keyword));

        if is_type {
            types.push(chunk.to_string());
        } else if declaration.starts_with("static ") {
            methods.push(chunk.to_string());
        } else {
            statements.push(chunk);
        }
    }

    ProgramParts {
        statements: statements.join("\n\n"),
        methods,
        types,
    }
}

fn indent(text: &str, levels: usize) -> String {
    let padding = "    ".repeat(levels);

    text.lines()
        .map(|line| {
            if line.is_empty() {
                String::new()
            } else {
                format!("{padding}{line}")
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

pub struct ExampleGenerator<'a> {
    model: &'a Model,
    ecma_type: &'a EcmaType,
    /// Namespaces referenced by the example being generated; they become using directives.
    used_namespaces: RefCell<BTreeSet<String>>,
    /// Generic parameters kept as type parameters (not substituted), for static abstract members.
    kept_type_parameters: RefCell<BTreeSet<String>>,
}

fn is_generic_param(id: &str) -> bool {
    let mut chars = id.chars();
    chars.next() == Some('T')
        && chars
            .next()
            .is_none_or(|ch| ch.is_ascii_uppercase() || ch.is_ascii_digit())
        && !id.contains('.')
}

fn primitive_keyword(full: &str) -> Option<&'static str> {
    Some(match full {
        "System.Boolean" => "bool",
        "System.Byte" => "byte",
        "System.SByte" => "sbyte",
        "System.Char" => "char",
        "System.Decimal" => "decimal",
        "System.Double" => "double",
        "System.Single" => "float",
        "System.Int32" => "int",
        "System.UInt32" => "uint",
        "System.Int64" => "long",
        "System.UInt64" => "ulong",
        "System.Int16" => "short",
        "System.UInt16" => "ushort",
        "System.Object" => "object",
        "System.String" => "string",
        "System.Void" => "void",
        "System.IntPtr" => "nint",
        "System.UIntPtr" => "nuint",
        _ => return None,
    })
}

/// A number that suits the parameter name: positions start at 0, counts are small,
/// upper bounds are larger than lower bounds.
fn integer_literal(lname: &str) -> &'static str {
    if lname.contains("index")
        || lname.contains("start")
        || lname.contains("offset")
        || lname == "position"
    {
        "0"
    } else if lname.contains("count") || lname.contains("length") {
        "2"
    } else if lname.contains("exclusive")
        || lname.contains("end")
        || lname.contains("max")
        || lname.contains("upper")
        || lname == "to"
    {
        "10"
    } else if lname.contains("inclusive")
        || lname.contains("min")
        || lname.contains("lower")
        || lname == "from"
    {
        "0"
    } else {
        "1"
    }
}

/// Hand-picked values for the arguments of well-known attributes, which already are valid
/// attribute arguments (no need to test them as constants).
fn known_attribute_argument(attribute: &str, parameter_name: &str) -> Option<String> {
    Some(match (attribute, parameter_name) {
        (name, "message") if name.starts_with("Obsolete") => "\"Use the new API instead.\"".into(),
        ("RequiresUnreferencedCode" | "RequiresDynamicCode", "message") => {
            "\"Uses reflection to read properties.\"".into()
        }
        ("RequiresAssemblyFiles", "message") => "\"Reads Assembly.Location.\"".into(),
        ("RequiresPreviewFeatures", "message") => "\"This API is in preview.\"".into(),
        ("UnsupportedOSPlatform", "message") => "\"Not available on this platform.\"".into(),
        ("LibraryImport", "libraryName") | ("DllImport", "dllName") => "\"libc\"".into(),
        ("JsonSerializable", "type") => "typeof(Person)".into(),
        ("JsonConverter", "converterType") => "typeof(JsonStringEnumConverter)".into(),
        ("GeneratedRegex", "matchTimeoutMilliseconds") => "1000".into(),
        ("Conditional", "conditionString") => "\"DEBUG\"".into(),
        ("DebuggerDisplay", "value") => "\"{Name}\"".into(),
        ("InternalsVisibleTo", "assemblyName") => "\"MyApp.Tests\"".into(),
        ("AttributeUsage", "validOn") => "AttributeTargets.Class".into(),
        ("CallerArgumentExpression", "parameterName") => "\"condition\"".into(),
        ("MethodImpl", "methodImplOptions") => "MethodImplOptions.AggressiveInlining".into(),
        ("JsonPropertyName", "name") => "\"name\"".into(),
        ("JsonDerivedType", "derivedType") => "typeof(Dog)".into(),
        ("JsonDerivedType", "typeDiscriminator") => "\"dog\"".into(),
        ("MemberNotNull", "member") => "nameof(Name)".into(),
        ("StringSyntax", "syntax") => "StringSyntaxAttribute.Regex".into(),
        ("JSImport", "functionName") => "\"globalThis.console.log\"".into(),
        ("Experimental", "diagnosticId") => "\"MYLIB001\"".into(),
        (_, "category") if attribute.contains("SuppressMessage") => "\"Trimming\"".into(),
        (_, "checkId") if attribute.contains("SuppressMessage") => {
            "\"IL2026:RequiresUnreferencedCode\"".into()
        }
        _ => return None,
    })
}

/// The complete example for attributes that are used one way only (`[GeneratedRegex]` on a
/// partial property, `[Flags]` on an enum, ...). `attr` is the attribute as applied,
/// e.g. `[Flags]`. Returns `None` for every other attribute.
fn attribute_template(attribute: &str, attr: &str, builder: &mut Builder) -> Option<String> {
    Some(match attribute {
        "GeneratedRegex" => format!(
            "Console.WriteLine(Patterns.Digits.IsMatch(\"Order 42\"));\n\npartial class Patterns\n{{\n    {attr}\n    internal static partial Regex Digits {{ get; }}\n}}"
        ),
        "LibraryImport" => format!(
            "Console.WriteLine(Native.getpid());\n\npartial class Native\n{{\n    {attr}\n    internal static partial int getpid();\n}}"
        ),
        "DllImport" => format!(
            "Console.WriteLine(Native.getpid());\n\nstatic class Native\n{{\n    {attr}\n    internal static extern int getpid();\n}}"
        ),
        "JsonSerializable" => {
            builder.usings.insert("System.Text.Json");
            format!(
                "var json = JsonSerializer.Serialize(new Person(\"Ada\"), AppJsonContext.Default.Person);\nConsole.WriteLine(json);\n\nrecord Person(string Name);\n\n{attr}\npartial class AppJsonContext : JsonSerializerContext\n{{\n}}"
            )
        }
        "JsonConverter" => {
            format!("class Order\n{{\n    {attr}\n    public DayOfWeek Day {{ get; set; }}\n}}")
        }
        "Conditional" => format!(
            "Log(\"Starting\");\n\n{attr}\nstatic void Log(string message) => Console.WriteLine(message);"
        ),
        "CallerMemberName" | "CallerFilePath" => format!(
            "Log(\"Saved\");\n\nstatic void Log(string message, {attr} string source = \"\")\n    => Console.WriteLine($\"{{source}}: {{message}}\");"
        ),
        "CallerLineNumber" => format!(
            "Log(\"Saved\");\n\nstatic void Log(string message, {attr} int line = 0)\n    => Console.WriteLine($\"line {{line}}: {{message}}\");"
        ),
        "CallerArgumentExpression" => format!(
            "Check(1 + 1 == 3);\n\nstatic void Check(bool condition, {attr} string expression = \"\")\n{{\n    if (!condition)\n    {{\n        Console.WriteLine($\"Failed: {{expression}}\");\n    }}\n}}"
        ),
        "Flags" => format!(
            "var access = Permissions.Read | Permissions.Write;\nConsole.WriteLine(access);\n\n{attr}\nenum Permissions\n{{\n    None = 0,\n    Read = 1,\n    Write = 2,\n    Execute = 4,\n}}"
        ),
        "NotNullWhen" | "MaybeNullWhen" => {
            let ty = if attribute == "NotNullWhen" {
                "string?"
            } else {
                "string"
            };
            format!(
                "if (TryFind(\"Ada\", out var name))\n{{\n    Console.WriteLine(name.Length);\n}}\n\nstatic bool TryFind(string key, {attr} out {ty} value)\n{{\n    value = key == \"Ada\" ? \"Ada Lovelace\" : null;\n    return value != null;\n}}"
            )
        }
        "MemberNotNull" => format!(
            "class Person\n{{\n    public string? Name {{ get; private set; }}\n\n    {attr}\n    public void Load() => Name = \"Ada\";\n}}"
        ),
        "JsonDerivedType" => format!(
            "{attr}\nclass Animal\n{{\n    public string Name {{ get; set; }}\n}}\n\nclass Dog : Animal\n{{\n}}"
        ),
        "StringSyntax" => {
            builder.usings.insert("System.Text.RegularExpressions");
            format!(
                "Console.WriteLine(IsMatch(\"Order 42\", @\"\\d+\"));\n\nstatic bool IsMatch(string input, {attr} string pattern)\n    => Regex.IsMatch(input, pattern);"
            )
        }
        "JSImport" => format!(
            "partial class Interop\n{{\n    {attr}\n    internal static partial void Log(string message);\n}}"
        ),
        "JSExport" => format!(
            "partial class Interop\n{{\n    {attr}\n    internal static string Greet(string name) => $\"Hello, {{name}}!\";\n}}"
        ),
        "ThreadStatic" => format!(
            "class RequestContext\n{{\n    {attr}\n    private static int requestCount;\n}}"
        ),
        "AttributeUsage" => {
            format!("{attr}\nclass AuditAttribute : Attribute\n{{\n}}")
        }
        "DebuggerDisplay" => {
            format!("{attr}\nclass Person\n{{\n    public string Name {{ get; set; }}\n}}")
        }
        "ModuleInitializer" => format!(
            "static class Startup\n{{\n    {attr}\n    internal static void Init() => Console.WriteLine(\"Loaded\");\n}}"
        ),
        _ => return None,
    })
}

/// The result of looking a type up among the generic types that have a ready-made value.
enum GenericValue {
    NotGeneric,
    /// A known generic type; the value is `None` if one of its arguments has no value.
    Known(Option<String>),
}

/// The static abstract members of an interface are called through a generic wrapper method:
/// `void Example<TSelf>() where TSelf : IFoo<TSelf>`.
struct GenericSelf {
    /// The type parameter list, e.g. `TSelf` or `TSelf, TOther`.
    type_parameters: String,
    where_clauses: String,
    /// The first type parameter; the call is made on it.
    first: String,
}

/// How a member is reached when it is not simply called on a variable.
struct CallTarget {
    /// For an explicit interface implementation: (interface type, member name).
    explicit: Option<(String, String)>,
    generic_self: Option<GenericSelf>,
}

/// How one member is called: its arguments and receiver, shared by every kind of member.
struct CallSite<'m> {
    member: &'m EcmaMember,
    /// The arguments as written in the call (`out var x`, `ref y`, `1`, ...).
    arguments: Vec<String>,
    /// Variables for `out` parameters as (name, full type name); printed after the call.
    out_variables: Vec<(String, String)>,
    /// Variables declared for arguments as (name, C# type); printed after calls that change them.
    local_arguments: Vec<(String, String)>,
    /// The first argument of an extension method, which is the receiver.
    extension_receiver: Option<String>,
    /// For an explicit interface implementation: (interface type, member name).
    explicit: Option<(String, String)>,
    generic_self: Option<GenericSelf>,
    is_static: bool,
    type_name: String,
    /// The member name as written at the call site.
    call_name: String,
    /// The receiver variable, filled in the first time it is needed.
    receiver_variable: RefCell<Option<String>>,
}

impl CallSite<'_> {
    fn joined_arguments(&self) -> String {
        self.arguments.join(", ")
    }

    /// True when the member is called on a receiver variable that the example declares.
    fn has_plain_receiver(&self) -> bool {
        self.extension_receiver.is_none()
            && self.generic_self.is_none()
            && self.explicit.is_none()
            && !self.is_static
            && self.member.kind != MemberKind::Constructor
    }
}

/// Parameters the example cannot write down: pointers, `TypedReference` and similar.
fn has_unsupported_parameters(member: &EcmaMember) -> bool {
    member.param_types.iter().any(|parameter_type| {
        parameter_type.contains('*')
            || parameter_type.contains("TypedReference")
            || parameter_type.contains("ArgIterator")
            || parameter_type.contains("RuntimeArgumentHandle")
    }) || member.signature.contains("__arglist")
        || member
            .return_type
            .as_deref()
            .is_some_and(|return_type_name| return_type_name.contains('*'))
}

/// The C# operator for an `op_` name (`Addition` -> `+`), or "" if it is not a binary one.
fn binary_operator(operator_name: &str) -> &'static str {
    match operator_name {
        "Addition" => "+",
        "Subtraction" => "-",
        "Multiply" => "*",
        "Division" => "/",
        "Modulus" => "%",
        "Equality" => "==",
        "Inequality" => "!=",
        "LessThan" => "<",
        "GreaterThan" => ">",
        "LessThanOrEqual" => "<=",
        "GreaterThanOrEqual" => ">=",
        "BitwiseAnd" => "&",
        "BitwiseOr" => "|",
        "ExclusiveOr" => "^",
        "LeftShift" => "<<",
        "RightShift" => ">>",
        "UnsignedRightShift" => ">>>",
        _ => "",
    }
}

/// The C# operator for an `op_` name (`UnaryNegation` -> `-`), or "" if it is not a unary one.
fn unary_operator(operator_name: &str) -> &'static str {
    match operator_name {
        "UnaryNegation" => "-",
        "UnaryPlus" => "+",
        "LogicalNot" => "!",
        "OnesComplement" => "~",
        _ => "",
    }
}

fn safe_name(name: &str) -> String {
    if KEYWORDS.binary_search(&name).is_ok() {
        format!("@{name}")
    } else {
        name.to_string()
    }
}

/// `HttpClient` -> `httpClient`, `IEnumerable` -> `enumerable`, `String` -> `stringValue`.
fn camel(simple: &str) -> String {
    let stem = if simple.len() > 1
        && simple.starts_with('I')
        && simple[1..2].chars().all(|ch| ch.is_ascii_uppercase())
    {
        &simple[1..]
    } else {
        simple
    };
    let mut chars = stem.chars();
    let name = match chars.next() {
        Some(first) => first.to_lowercase().collect::<String>() + chars.as_str(),
        None => "value".to_string(),
    };

    if KEYWORDS.binary_search(&name.as_str()).is_ok() {
        format!("{name}Value")
    } else {
        name
    }
}

/// Split a parameter list at top-level commas.
fn split_top(parameter_list: &str) -> Vec<String> {
    let mut output = Vec::new();
    let mut depth = 0;
    let mut current = String::new();

    for ch in parameter_list.chars() {
        match ch {
            '<' | '(' | '[' => depth += 1,
            '>' | ')' | ']' => depth -= 1,
            ',' if depth == 0 => {
                output.push(current.trim().to_string());
                current.clear();
                continue;
            }
            _ => {}
        }

        current.push(ch);
    }

    if !current.trim().is_empty() {
        output.push(current.trim().to_string());
    }

    output
}

/// The parameter list text of a signature: `(…)`, or `[…]` for indexers.
fn param_list(signature: &str) -> Option<&str> {
    let (open, close) = if signature.contains("this[") {
        ('[', ']')
    } else {
        ('(', ')')
    };
    let start = if open == '[' {
        signature.find("this[")? + 4
    } else {
        signature.find(open)?
    };
    let mut depth = 0;

    for (offset, ch) in signature[start..].char_indices() {
        if ch == open {
            depth += 1;
        } else if ch == close {
            depth -= 1;

            if depth == 0 {
                return Some(&signature[start + 1..start + offset]);
            }
        }
    }

    None
}

/// Modifiers per parameter: `out`, `ref`, `in`, `this`, `params` or "".
fn param_modifiers(signature: &str, count: usize) -> Vec<&'static str> {
    let pieces = param_list(signature).map_or_default(split_top);
    (0..count)
        .map(|index| {
            let Some(piece) = pieces.get(index) else {
                return "";
            };
            let mut piece = piece.as_str();

            while piece.starts_with('[') {
                piece = piece
                    .find(']')
                    .map_or(piece, |close| piece[close + 1..].trim_start());
            }

            let words: Vec<&str> = piece.split_whitespace().take(3).collect();

            if words.first() == Some(&"this") {
                "this"
            } else if words.contains(&"out") {
                "out"
            } else if words.contains(&"ref") {
                "ref"
            } else if words.first() == Some(&"in") {
                "in"
            } else if words.first() == Some(&"params") {
                "params"
            } else {
                ""
            }
        })
        .collect()
}

/// The name with every `<...>` part removed, so generic parameters stay out of class names.
fn without_generics(name: &str) -> String {
    let mut depth = 0;

    name.chars()
        .filter(|character| match character {
            '<' => {
                depth += 1;
                false
            }
            '>' => {
                depth -= 1;
                false
            }
            _ => depth == 0,
        })
        .collect()
}

/// Top-level generic arguments: `Func<int, bool>` -> (`Func`, [`int`, `bool`]).
fn generic_args(csharp_type: &str) -> (&str, Vec<String>) {
    match (csharp_type.find('<'), csharp_type.rfind('>')) {
        (Some(open), Some(close)) if close > open && close == csharp_type.len() - 1 => (
            &csharp_type[..open],
            split_top(&csharp_type[open + 1..close]),
        ),
        _ => (csharp_type, Vec::new()),
    }
}

const LAMBDA_NAMES: [&str; 6] = ["x", "y", "z", "w", "v", "u"];

fn lambda_params(count: usize) -> String {
    match count {
        0 => "()".into(),
        1 => "x".into(),
        _ => format!(
            "({})",
            LAMBDA_NAMES
                .iter()
                .take(count)
                .copied()
                .collect::<Vec<_>>()
                .join(", ")
        ),
    }
}

impl<'a> ExampleGenerator<'a> {
    pub fn new(model: &'a Model, ecma_type: &'a EcmaType) -> Self {
        ExampleGenerator {
            model,
            ecma_type,
            used_namespaces: RefCell::new(BTreeSet::new()),
            kept_type_parameters: RefCell::new(BTreeSet::new()),
        }
    }

    /// Render the builder, adding using directives for the type's own namespace
    /// and every namespace referenced while generating.
    fn done(&self, builder: Builder, label: &str) -> Option<String> {
        let mut namespaces = std::mem::take(&mut *self.used_namespaces.borrow_mut());
        namespaces.insert(self.ecma_type.namespace.clone());
        // Only real namespaces: a nested type written `System.Environment.SpecialFolder`
        // would otherwise produce `using System.Environment;`.
        namespaces.retain(|namespace| self.model.namespaces.contains_key(namespace));

        builder.finish(namespaces, &self.class_name(label))
    }

    /// `StringTrimExample`: the type's name, the member's name, then `Example`.
    fn class_name(&self, label: &str) -> String {
        // Generic parameters are dropped, and an explicit interface member keeps only the part
        // after its interface name.
        let type_name = without_generics(&self.ecma_type.name);
        let member_name = without_generics(label);
        let member_name = member_name.rsplit('.').next().unwrap_or_default();
        let name = format!("{type_name}{member_name}");
        let mut letters: Vec<char> = name
            .chars()
            .filter(|letter| letter.is_alphanumeric())
            .collect();

        if let Some(first) = letters.first_mut() {
            *first = first.to_ascii_uppercase();
        }

        format!("{}Example", letters.into_iter().collect::<String>())
    }

    fn substitute_type_parameter(&self, generic: &str, extra_sig: &str) -> String {
        if self.kept_type_parameters.borrow().contains(generic) {
            return generic.to_string();
        }

        let class_constrained =
            |signature_text: &str| signature_text.contains(&format!("where {generic} : class"));

        if class_constrained(&self.ecma_type.signature)
            || class_constrained(extra_sig)
            || generic == "TKey"
        {
            "string".into()
        } else {
            "int".into()
        }
    }

    /// Type parameters of the current type: `IAdditionOperators<TSelf,TOther,TResult>` -> [`TSelf`, `TOther`, `TResult`].
    fn own_type_params(&self) -> Vec<String> {
        let name = &self.ecma_type.name;

        match (name.find('<'), name.rfind('>')) {
            (Some(open), Some(close)) if close > open => split_top(&name[open + 1..close])
                .into_iter()
                .map(|parameter| {
                    parameter
                        .trim_start_matches("in ")
                        .trim_start_matches("out ")
                        .trim()
                        .to_string()
                })
                .collect(),
            _ => Vec::new(),
        }
    }

    /// Where clauses for a generic wrapper that calls a static abstract member of this interface.
    fn static_interface_where_clauses(&self, first: &str) -> String {
        let iface = self.own_csharp_type();
        let own = self
            .ecma_type
            .signature
            .find(" where ")
            .map_or_default(|index| self.ecma_type.signature[index + 1..].trim().to_string());
        let mut clauses: Vec<String> = if own.is_empty() {
            Vec::new()
        } else {
            own.split(" where ")
                .map(|clause| clause.trim_start_matches("where ").trim().to_string())
                .collect()
        };

        match clauses
            .iter_mut()
            .find(|clause| clause.starts_with(&format!("{first} :")))
        {
            Some(clause) => {
                if !clause.split([',', ':']).any(|part| part.trim() == iface) {
                    let _ = write!(clause, ", {iface}");
                }
            }
            None => clauses.insert(0, format!("{first} : {iface}")),
        }
        clauses
            .iter()
            .map(|clause| format!("where {clause}"))
            .collect::<Vec<_>>()
            .join(" ")
    }

    /// Full ECMA type name (or short C#) -> C# source type with generics substituted.
    fn to_csharp_type(&self, full: &str, signature_context: &str) -> String {
        let mut output = String::new();
        let chars: Vec<char> = full.chars().collect();
        let mut position = 0;

        while position < chars.len() {
            let ch = chars[position];

            if ch.is_alphabetic() || ch == '_' {
                let start = position;

                while position < chars.len()
                    && (chars[position].is_alphanumeric()
                        || matches!(chars[position], '_' | '.' | '`'))
                {
                    position += 1;
                }

                let identifier: String = chars[start..position].iter().collect();
                let identifier = identifier
                    .split('`')
                    .next()
                    .unwrap_or(&identifier)
                    .to_string();

                if let Some(keyword) = primitive_keyword(&identifier) {
                    output.push_str(keyword);
                } else if is_generic_param(&identifier) {
                    output
                        .push_str(&self.substitute_type_parameter(&identifier, signature_context));
                } else {
                    if let Some((namespace, _)) = identifier.rsplit_once('.') {
                        self.used_namespaces
                            .borrow_mut()
                            .insert(namespace.to_string());
                    }

                    output.push_str(identifier.rsplit('.').next().unwrap_or(&identifier));
                }
                continue;
            }

            match ch {
                '+' => output.push('.'),
                '&' => {}
                ',' => {
                    output.push_str(", ");

                    while position + 1 < chars.len() && chars[position + 1] == ' ' {
                        position += 1;
                    }
                }
                _ => output.push(ch),
            }
            position += 1;
        }

        output
    }

    /// For types with `Parse`: a string that parses, and a format that round-trips it.
    fn parse_sample(&self) -> Option<(&'static str, &'static str)> {
        Some(match self.ecma_type.docid.strip_prefix("System.")? {
            "Byte"
            | "SByte"
            | "Int16"
            | "UInt16"
            | "Int32"
            | "UInt32"
            | "Int64"
            | "UInt64"
            | "Int128"
            | "UInt128"
            | "IntPtr"
            | "UIntPtr"
            | "Numerics.BigInteger" => ("42", "N0"),
            "Single" | "Double" | "Decimal" | "Half" | "Runtime.InteropServices.NFloat" => {
                ("3.14", "N2")
            }
            "DateTime" | "DateTimeOffset" | "DateOnly" => ("2024-01-15", "yyyy-MM-dd"),
            "TimeOnly" => ("10:30", "HH:mm"),
            "TimeSpan" => ("01:30:00", "c"),
            "Guid" => ("3f2504e0-4f89-11d3-9a0c-0305e82c3301", "D"),
            "Version" => ("1.2.3", ""),
            "Boolean" => ("true", ""),
            "Char" => ("a", ""),
            "Net.IPAddress" => ("192.168.1.1", ""),
            "Net.IPEndPoint" => ("192.168.1.1:8080", ""),
            "Net.IPNetwork" => ("192.168.1.0/24", ""),
            "Net.Http.Headers.MediaTypeHeaderValue"
            | "Net.Http.Headers.MediaTypeWithQualityHeaderValue" => ("application/json", ""),
            "Net.Http.Headers.AuthenticationHeaderValue" => ("Bearer abc123", ""),
            "Net.Http.Headers.CacheControlHeaderValue" => ("no-cache", ""),
            "Net.Http.Headers.ProductInfoHeaderValue" | "Net.Http.Headers.ProductHeaderValue" => {
                ("MyApp/1.0", "")
            }
            _ => return None,
        })
    }

    fn enum_first_value(&self, full: &str) -> Option<String> {
        let docid = sig::type_refs(full).last()?.1.clone();
        let enum_type = &self.model.types[*self.model.by_docid.get(&docid)?];

        if enum_type.kind != TypeKind::Enum {
            return None;
        }

        let name = self.to_csharp_type(&enum_type.name, "");
        let picked = match name.as_str() {
            "BindingFlags" => return Some("BindingFlags.Public | BindingFlags.Instance".into()),
            "NumberStyles" => "Any",
            "FileMode" => "OpenOrCreate",
            "RegexOptions" => "IgnoreCase",
            _ => "None",
        };
        let fields = || {
            enum_type
                .members
                .iter()
                .filter(|member| member.kind == MemberKind::Field && member.name != "value__")
        };
        // Flags-style enums read best with no flags set; otherwise the first member.
        let field = fields()
            .find(|member| member.name == picked)
            .or_else(|| fields().next())?;

        Some(format!("{name}.{}", field.name))
    }

    /// `Activity+Enumerator<T>` -> `Enumerator`
    fn simple(&self) -> String {
        model::simple_name(&self.ecma_type.name.replace('+', ".")).to_string()
    }

    fn kind_of(&self, full: &str) -> Option<TypeKind> {
        let docid = sig::type_refs(full).last()?.1.clone();
        self.model
            .by_docid
            .get(&docid)
            .map(|type_index| self.model.types[*type_index].kind)
    }

    /// A sensible value for a type, or None when the caller should receive it as a parameter.
    fn value(
        &self,
        csharp_type: &str,
        full: Option<&str>,
        name: &str,
        builder: &mut Builder,
    ) -> Option<String> {
        let lname = name.to_lowercase();
        let csharp_type = csharp_type.trim();

        if let Some(inner) = csharp_type.strip_suffix('?') {
            return self.value(inner, None, name, builder);
        }

        if let Some(literal) = self.literal_value(csharp_type, &lname, builder) {
            return Some(literal);
        }

        // Arrays.
        if let Some(elem) = csharp_type.strip_suffix("[]") {
            if elem.contains('[') {
                return None;
            }

            return self.collection(elem, name, builder);
        }

        if csharp_type.contains("[,") {
            return None;
        }

        let (base, args) = generic_args(csharp_type);

        if let GenericValue::Known(value) = self.generic_value(base, &args, &lname, name, builder) {
            return value;
        }

        if let Some(full) = full {
            if let Some(enum_value) = self.enum_first_value(full) {
                return Some(enum_value);
            }

            if self.kind_of(full) == Some(TypeKind::Struct) && !csharp_type.contains("Span") {
                return Some("default".into());
            }
        }

        None
    }

    /// Literal values for numbers, strings and well-known library types. `lname` is the
    /// lowercased parameter name, which picks the number or text (`index` -> 0, `path` -> a file).
    fn literal_value(
        &self,
        csharp_type: &str,
        lname: &str,
        builder: &mut Builder,
    ) -> Option<String> {
        let literal = match csharp_type {
            "int" | "long" | "short" | "uint" | "ulong" | "ushort" | "byte" | "sbyte" | "nint"
            | "nuint" | "Int128" | "UInt128" => integer_literal(lname).to_string(),
            "double" => "1.5".into(),
            "float" => "1.5f".into(),
            "decimal" => "1.5m".into(),
            "bool" => "true".into(),
            "char" => "'a'".into(),
            "object" => "new object()".into(),
            "string" => self.string_literal(lname),
            _ => return Self::well_known_value(csharp_type, builder),
        };

        Some(literal)
    }

    /// Text for a `string` parameter, chosen by what its name suggests.
    fn string_literal(&self, lname: &str) -> String {
        let sample = self.parse_sample();

        if let Some((text, _)) = sample.filter(|_| {
            matches!(
                lname,
                "s" | "input" | "value" | "text" | "str" | "utf8text" | "ipstring" | "ipspan"
            )
        }) {
            format!("\"{text}\"")
        } else if let Some((_, format)) =
            sample.filter(|(_, format_text)| !format_text.is_empty() && lname == "format")
        {
            format!("\"{format}\"")
        } else if lname == "message" {
            "\"Houston, we have a problem.\"".into()
        } else if lname.contains("searchpattern") {
            "\"*.txt\"".into()
        } else if lname == "pattern" {
            "@\"\\d+\"".into()
        } else if lname == "json" {
            "\"{\\\"name\\\":\\\"Ada\\\"}\"".into()
        } else if lname == "culturename" || lname == "culture" {
            "\"en-US\"".into()
        } else if lname.starts_with("host") {
            "\"localhost\"".into()
        } else if lname.contains("path") || lname.contains("file") {
            "\"example.txt\"".into()
        } else if lname.contains("format") {
            "\"{0}\"".into()
        } else if lname.contains("uri") || lname.contains("url") {
            "\"https://example.com\"".into()
        } else if lname.contains("separator") || lname.contains("delimiter") {
            "\",\"".into()
        } else if lname.contains("name") {
            "\"Ada Lovelace\"".into()
        } else {
            "\"It works on my machine.\"".into()
        }
    }

    /// Ready-made values for common library types. Some need a `using` directive.
    fn well_known_value(csharp_type: &str, builder: &mut Builder) -> Option<String> {
        Some(match csharp_type {
            "TimeSpan" => "TimeSpan.FromSeconds(1)".into(),
            "DateTime" => "new DateTime(1985, 10, 26, 1, 21, 0)".into(),
            "DateTimeOffset" => "new DateTimeOffset(1985, 10, 26, 1, 21, 0, TimeSpan.Zero)".into(),
            "DateOnly" => "new DateOnly(1985, 10, 26)".into(),
            "TimeOnly" => "new TimeOnly(1, 21)".into(),
            "Guid" => "new Guid(\"c0ffee00-dead-beef-cafe-000000000042\")".into(),
            "Half" => "(Half)1.5".into(),
            "NFloat" => "(NFloat)1.5".into(),
            "Complex" => "new Complex(1, 2)".into(),
            "HashAlgorithmName" => "HashAlgorithmName.SHA256".into(),
            "Type" => "typeof(int)".into(),
            "Version" => "new Version(1, 0)".into(),
            "Uri" => "new Uri(\"https://example.com\")".into(),
            "Random" => "new Random(42)".into(),
            "Exception" => "new Exception(\"Houston, we have a problem.\")".into(),
            "StringComparison" => "StringComparison.Ordinal".into(),
            "StringComparer" => "StringComparer.Ordinal".into(),
            "AsyncCallback" => "ar => { }".into(),
            "EventHandler" => "(sender, e) => { }".into(),
            "EventArgs" => "EventArgs.Empty".into(),
            "Task" => "Task.CompletedTask".into(),
            "ValueTask" => "ValueTask.CompletedTask".into(),
            "CancellationToken" => {
                builder.usings.insert("System.Threading");
                "CancellationToken.None".into()
            }
            "Encoding" => {
                builder.usings.insert("System.Text");
                "Encoding.UTF8".into()
            }
            "StringBuilder" => {
                builder.usings.insert("System.Text");
                "new StringBuilder(\"It works on my machine.\")".into()
            }
            "CultureInfo" | "IFormatProvider" => {
                builder.usings.insert("System.Globalization");
                "CultureInfo.InvariantCulture".into()
            }
            "Stream" | "MemoryStream" => {
                builder.usings.insert("System.IO");
                "new MemoryStream()".into()
            }
            "TextReader" | "StringReader" => {
                builder.usings.insert("System.IO");
                "new StringReader(\"It works on my machine.\")".into()
            }
            "TextWriter" | "StringWriter" => {
                builder.usings.insert("System.IO");
                "new StringWriter()".into()
            }
            _ => return None,
        })
    }

    /// Values for generic types (`List<int>`, `Func<int, bool>`, ...).
    ///
    /// Returns `NotGeneric` when `base` is not a generic type this knows. `Known(None)` means it
    /// is, but an argument could not be given a value, so the caller must not try anything else.
    fn generic_value(
        &self,
        base: &str,
        args: &[String],
        lname: &str,
        name: &str,
        builder: &mut Builder,
    ) -> GenericValue {
        let value = match (base, args.len()) {
            ("Vector64" | "Vector128" | "Vector256" | "Vector512" | "Vector", 1) => self
                .value(&args[0], None, name, builder)
                .map(|element_value| {
                    if base == "Vector" {
                        format!("new Vector<{}>({element_value})", args[0])
                    } else {
                        format!("{base}.Create<{}>({element_value})", args[0])
                    }
                }),
            ("ReadOnlySpan", 1) if args[0] == "byte" && lname.starts_with("utf8") => self
                .value("string", None, name, builder)
                .map(|text| format!("{text}u8")),
            (
                "IEnumerable"
                | "IList"
                | "ICollection"
                | "IReadOnlyList"
                | "IReadOnlyCollection"
                | "List"
                | "Span"
                | "ReadOnlySpan"
                | "HashSet",
                1,
            ) => {
                if base == "ReadOnlySpan" && args[0] == "char" {
                    self.value("string", None, name, builder)
                } else {
                    self.collection(&args[0], name, builder)
                }
            }
            ("Memory" | "ReadOnlyMemory" | "ArraySegment", 1) => {
                self.collection(&args[0], name, builder).map(|items| {
                    format!(
                        "new {}[] {{ {} }}",
                        args[0],
                        items.trim_start_matches('[').trim_end_matches(']')
                    )
                })
            }
            ("Dictionary" | "IDictionary" | "IReadOnlyDictionary", 2) => self
                .value(&args[0], None, "key", builder)
                .and_then(|key_value| {
                    self.value(&args[1], None, "value", builder)
                        .map(|item_value| {
                            format!(
                                "new Dictionary<{}, {}> {{ [{key_value}] = {item_value} }}",
                                args[0], args[1]
                            )
                        })
                }),
            ("KeyValuePair", 2) => {
                self.value(&args[0], None, "key", builder)
                    .and_then(|key_value| {
                        self.value(&args[1], None, "value", builder)
                            .map(|item_value| {
                                format!(
                                    "new KeyValuePair<{}, {}>({key_value}, {item_value})",
                                    args[0], args[1]
                                )
                            })
                    })
            }
            ("Task" | "ValueTask", 1) => {
                self.value(&args[0], None, name, builder)
                    .map(|result_value| {
                        if base == "Task" {
                            format!("Task.FromResult({result_value})")
                        } else {
                            format!("ValueTask.FromResult({result_value})")
                        }
                    })
            }
            ("Nullable", 1) => self.value(&args[0], None, name, builder),
            ("IComparer" | "Comparer", 1) => Some(format!("Comparer<{}>.Default", args[0])),
            ("IEqualityComparer" | "EqualityComparer", 1) => {
                Some(format!("EqualityComparer<{}>.Default", args[0]))
            }
            ("Func", arity) if arity >= 1 => {
                Self::func_lambda(&args[..arity - 1], &args[arity - 1]).or_else(|| {
                    self.value(&args[arity - 1], None, "result", builder)
                        .map(|return_value| {
                            format!("{} => {return_value}", lambda_params(arity - 1))
                        })
                })
            }
            ("Action", arity) => Some(format!("{} => {{ }}", lambda_params(arity))),
            ("Predicate", 1) => Some(Self::predicate(&args[0], false)),
            ("Comparison", 1) => Some(match args[0].as_str() {
                "int" | "string" => "(x, y) => y.CompareTo(x)".into(),
                _ => "(x, y) => 0".into(),
            }),
            ("Converter", 2) => Self::func_lambda(&args[..1], &args[1]).or_else(|| {
                self.value(&args[1], None, "result", builder)
                    .map(|return_value| format!("x => {return_value}"))
            }),
            ("EventHandler", 1) => Some("(sender, e) => { }".into()),
            _ => return GenericValue::NotGeneric,
        };

        GenericValue::Known(value)
    }

    fn collection(&self, elem: &str, name: &str, builder: &mut Builder) -> Option<String> {
        let numeric = matches!(
            elem,
            "int"
                | "long"
                | "short"
                | "uint"
                | "ulong"
                | "ushort"
                | "byte"
                | "sbyte"
                | "double"
                | "float"
                | "decimal"
        );

        if numeric {
            let suffix = match elem {
                "double" => ".0",
                "float" => "f",
                "decimal" => "m",
                _ => "",
            };

            return Some(format!("[1{suffix}, 2{suffix}, 3{suffix}]"));
        }

        let one = self.value(elem, None, name, builder)?;

        if elem == "string"
            && name == "formats"
            && let Some((_, format)) = self
                .parse_sample()
                .filter(|(_, format_text)| !format_text.is_empty())
        {
            return Some(format!("[\"{format}\"]"));
        }

        if elem == "string" {
            return Some("[\"apple\", \"banana\", \"cherry\"]".into());
        }

        Some(format!("[{one}, {one}]"))
    }

    fn own_csharp_type(&self) -> String {
        self.to_csharp_type(&self.ecma_type.name, "")
    }

    fn has_default_ctor(&self) -> bool {
        let signature = &self.ecma_type.signature;

        if signature.contains("abstract ")
            || signature.contains("static ")
            || self.ecma_type.kind == TypeKind::Interface
        {
            return false;
        }

        self.ecma_type.kind == TypeKind::Struct
            || self.ecma_type.members.iter().any(|member| {
                member.kind == MemberKind::Constructor
                    && member.param_types.is_empty()
                    && member.signature.starts_with("public")
            })
    }

    /// Declare a receiver variable for instance members.
    fn receiver(&self, builder: &mut Builder) -> String {
        let type_name = self.own_csharp_type();
        // Primitives start from a literal: `int number = 42;`, not `new Int32()`.
        if let Some(keyword) = primitive_keyword(&self.ecma_type.docid)
            .filter(|candidate| *candidate != "object" && *candidate != "void")
        {
            let literal = match keyword {
                "string" => "\"Hello\"".to_string(),
                "bool" => "true".into(),
                "char" => "'a'".into(),
                "double" => "3.5".into(),
                "float" => "3.5f".into(),
                "decimal" => "3.5m".into(),
                _ => typed_literal(keyword, "42"),
            };
            let name = builder.unique(if keyword == "string" {
                "text"
            } else if keyword == "bool" {
                "flag"
            } else if keyword == "char" {
                "letter"
            } else {
                "number"
            });
            builder.declare(keyword, &name, Some(literal));

            return name;
        }

        let name = builder.unique(&camel(&self.simple()));

        if let Some(init) = self.seeded_new(&type_name, builder) {
            builder.declare("var", &name, Some(init));
        } else if self.has_default_ctor() {
            builder.declare("var", &name, Some(format!("new {type_name}()")));
        } else {
            builder.declare(&type_name, &name, None);
        }

        name
    }

    /// A receiver that already holds data, so `Find`, `IndexOf`, `CopyTo`, `Pop`... have something
    /// to work on: `new List<int>([1, 2, 3])`, `new Dictionary<string, int> { { "a", 1 }, ... }`.
    fn seeded_new(&self, type_name: &str, builder: &mut Builder) -> Option<String> {
        if self.ecma_type.signature.contains("abstract ")
            || self.ecma_type.signature.contains("static ")
            || !matches!(self.ecma_type.kind, TypeKind::Class | TypeKind::Struct)
        {
            return None;
        }

        let public = |member: &&EcmaMember| {
            member.signature.starts_with("public") && !member.is_explicit_impl()
        };
        let type_parameters = self.own_type_params();
        let word = |type_parameter: &str| -> Option<(String, [&'static str; 3])> {
            let csharp_type = self.substitute_type_parameter(type_parameter, "");

            match csharp_type.as_str() {
                "int" => Some((csharp_type, ["1", "2", "3"])),
                "string" => Some((csharp_type, [r#""apple""#, r#""banana""#, r#""cherry""#])),
                _ => None,
            }
        };

        match type_parameters.as_slice() {
            [element] => {
                let (csharp_type, items) = word(element)?;
                let ienum = format!("System.Collections.Generic.IEnumerable<{element}>");
                let from_items = self.ecma_type.members.iter().filter(public).any(|member| {
                    member.kind == MemberKind::Constructor && member.param_types == [ienum.clone()]
                });

                if from_items {
                    let list = self.collection(&csharp_type, "items", builder)?;

                    return Some(format!("new {type_name}({list})"));
                }

                let has_add = self.ecma_type.members.iter().filter(public).any(|member| {
                    member.kind == MemberKind::Method
                        && member.name == "Add"
                        && !member.signature.contains("static ")
                        && member.param_types == [element.clone()]
                });
                (has_add && self.has_default_ctor())
                    .then(|| format!("new {type_name} {{ {} }}", items.join(", ")))
            }
            [key_type, value_type] => {
                let (_, keys) = word(key_type)?;
                let (value_csharp_type, vals) = word(value_type)?;
                let vals = if value_csharp_type == "string" {
                    [r#""one""#, r#""two""#, r#""three""#]
                } else {
                    vals
                };
                let has_add = self.ecma_type.members.iter().filter(public).any(|member| {
                    member.kind == MemberKind::Method
                        && member.name == "Add"
                        && !member.signature.contains("static ")
                        && member.param_types == [key_type.clone(), value_type.clone()]
                });
                (has_add && self.has_default_ctor()).then(|| {
                    let pairs: Vec<String> = keys
                        .iter()
                        .zip(vals)
                        .map(|(key_type, value_type)| format!("{{ {key_type}, {value_type} }}"))
                        .collect();

                    format!("new {type_name} {{ {} }}", pairs.join(", "))
                })
            }
            _ => None,
        }
    }

    /// Lambda for `Predicate<T>` / `Func<T, bool>`; `missing` makes it match nothing.
    fn predicate(elem: &str, missing: bool) -> String {
        match (elem, missing) {
            ("int", false) => "x => x > 1".into(),
            ("int", true) => "x => x > 99".into(),
            ("string", false) => r#"x => x == "banana""#.into(),
            ("string", true) => r#"x => x == "z""#.into(),
            _ => "x => true".into(),
        }
    }

    /// Lambdas that do something visible with the common element types.
    fn func_lambda(params: &[String], return_type: &str) -> Option<String> {
        let argument_types: Vec<&str> = params.iter().map(String::as_str).collect();
        Some(
            match (argument_types.as_slice(), return_type) {
                ([only_type], "bool") => return Some(Self::predicate(only_type, false)),
                (["int"], "int") => "x => x * 2",
                (["int"], "string") => "x => x.ToString()",
                (["string"], "int") => "x => x.Length",
                (["string"], "string") => "x => x.ToUpper()",
                (["int", "int"] | ["string", "string"], "bool") => "(x, y) => x == y",
                (["int", "int"], "int") | (["string", "string"], "string") => "(x, y) => x + y",
                _ => return None,
            }
            .into(),
        )
    }

    /// Method type parameters that cannot be inferred from arguments need explicit type arguments.
    fn explicit_type_args(&self, member: &EcmaMember) -> String {
        let marker = format!("{}<", base_name(&member.name));

        let Some(marker_start) = member.signature.find(&marker) else {
            return String::new();
        };
        let rest = &member.signature[marker_start + marker.len()..];

        let Some(end) = rest.find('>') else {
            return String::new();
        };
        let gens: Vec<&str> = rest[..end]
            .split(',')
            .map(|generic_name| {
                generic_name
                    .trim()
                    .trim_start_matches("in ")
                    .trim_start_matches("out ")
            })
            .collect();
        let inferable = gens.iter().all(|generic_name| {
            member.param_types.iter().any(|parameter_type| {
                parameter_type
                    .split(|ch: char| !ch.is_alphanumeric())
                    .any(|word| word == *generic_name)
            })
        });

        if inferable {
            String::new()
        } else {
            format!(
                "<{}>",
                gens.iter()
                    .map(|generic_name| self
                        .substitute_type_parameter(generic_name, &member.signature))
                    .collect::<Vec<_>>()
                    .join(", ")
            )
        }
    }

    fn member_builder(&self, member: &EcmaMember) -> Option<Builder> {
        self.kept_type_parameters.borrow_mut().clear();

        if member.param_names.len() != member.param_types.len() {
            return None;
        }

        let CallTarget {
            explicit,
            generic_self,
        } = self.call_target(member)?;

        if has_unsupported_parameters(member) {
            return None;
        }

        let mut builder = Builder::default();

        if let Some(generic_self) = &generic_self {
            builder.generic = Some((
                generic_self.type_parameters.clone(),
                generic_self.where_clauses.clone(),
            ));
        }

        let site = self.call_site(member, explicit, generic_self, &mut builder);

        // Declared before the call, so setup and call can be told apart.
        if site.has_plain_receiver() {
            self.receiver_name(&site, &mut builder);
        }

        let call_start = builder.lines.len();

        match member.kind {
            MemberKind::Constructor => self.constructor_call(&site, &mut builder),
            MemberKind::Method => self.method_call(&site, &mut builder),
            MemberKind::Property => self.property_call(&site, &mut builder)?,
            MemberKind::Field => self.field_access(&site, &mut builder),
            MemberKind::Event => self.event_subscription(&site, &mut builder)?,
            MemberKind::Operator => self.operator_call(&site, &mut builder)?,
        }

        // Out variables are the other half of every `Try...` result.
        for (name, full) in &site.out_variables {
            self.show(&mut builder, name, Some(full));
        }

        // Separate the setup from the call with a blank line.
        if call_start > 0 && builder.lines.len() > call_start {
            builder.lines.insert(call_start, String::new());
        }

        Some(builder)
    }

    /// How the member is reached: through a cast to its interface (explicit implementation)
    /// or through a constrained type parameter (static abstract interface member).
    /// Returns `None` when the member cannot be shown at all.
    fn call_target(&self, member: &EcmaMember) -> Option<CallTarget> {
        // Explicit interface implementations are called through a cast to the interface.
        let explicit = if member.is_explicit_impl() {
            if member.signature.contains("static ") {
                return None;
            }

            let (iface, name) = split_explicit(&member.name)?;

            Some((
                self.to_csharp_type(iface, &member.signature),
                name.to_string(),
            ))
        } else {
            None
        };
        // Static abstract/virtual interface members are called through a constrained type parameter.
        let iface_static = self.ecma_type.kind == TypeKind::Interface
            && (member.signature.contains("static abstract ")
                || member.signature.contains("static virtual "));
        let public = member.signature.trim_start().starts_with("public")
            || explicit.is_some()
            || iface_static;

        if !public
            || !substitutable(&member.signature)
            || (!iface_static && !substitutable(&self.ecma_type.signature))
        {
            return None;
        }

        let mut generic_self = None;

        if iface_static {
            let mut type_parameters = self.own_type_params();

            if type_parameters.is_empty() {
                type_parameters.push("TSelf".into());
            }

            self.kept_type_parameters
                .borrow_mut()
                .extend(type_parameters.iter().cloned());
            let where_clauses = self.static_interface_where_clauses(&type_parameters[0]);
            generic_self = Some(GenericSelf {
                type_parameters: type_parameters.join(", "),
                where_clauses,
                first: type_parameters[0].clone(),
            });
        }

        Some(CallTarget {
            explicit,
            generic_self,
        })
    }

    /// Work out the call arguments, declaring a variable for each one that is not a literal.
    fn call_site<'m>(
        &self,
        member: &'m EcmaMember,
        explicit: Option<(String, String)>,
        generic_self: Option<GenericSelf>,
        builder: &mut Builder,
    ) -> CallSite<'m> {
        let mods = param_modifiers(&member.signature, member.param_types.len());
        let is_static = member.signature.contains("static ")
            || member.signature.contains(" const ")
            || self.ecma_type.kind == TypeKind::Enum;
        let mut arguments = Vec::new();
        let mut extension_receiver = None;
        // `out` variables and local arguments, printed after the call.
        let mut out_variables: Vec<(String, String)> = Vec::new();
        let mut local_arguments: Vec<(String, String)> = Vec::new();

        for (index, (pname, full)) in member
            .param_names
            .iter()
            .zip(&member.param_types)
            .enumerate()
        {
            let name = safe_name(pname);
            let csharp_type = self.to_csharp_type(full, &member.signature);
            let modifier = mods.get(index).copied().unwrap_or("");

            if modifier == "out" {
                builder.names.insert(name.clone());
                arguments.push(format!("out var {name}"));
                out_variables.push((name, full.clone()));
                continue;
            }

            let argument = self.value(&csharp_type, Some(full), pname, builder);

            // Simple literals go straight into the call; operators keep variables so the
            // expression reads `left + right`, and `ref`/`this` need a variable.
            let inline = member.kind != MemberKind::Operator
                && !matches!(modifier, "ref" | "this")
                && argument.as_deref().is_some_and(inlinable);

            if inline {
                let literal = typed_literal(&csharp_type, argument.as_deref().unwrap_or_default());
                let named = literal == "true"
                    || literal == "false"
                    || (member.param_types.len() > 1 && is_numeric_literal(&literal));
                let is_indexer = member.signature.contains("this[");
                arguments.push(if named && !is_indexer {
                    format!("{name}: {literal}")
                } else {
                    literal
                });
                continue;
            }

            if argument.is_some() {
                local_arguments.push((name.clone(), csharp_type.clone()));
            }

            builder.declare(&csharp_type, &name, argument);

            match modifier {
                "ref" => arguments.push(format!("ref {name}")),
                "this" if index == 0 => extension_receiver = Some(name),
                _ => arguments.push(name),
            }
        }

        // Member name as written at the call site.
        let call_name: String = explicit.as_ref().map_or_else(
            || base_name(&member.name).to_string(),
            |(_, name)| name.clone(),
        );

        CallSite {
            member,
            arguments,
            out_variables,
            local_arguments,
            extension_receiver,
            explicit,
            generic_self,
            is_static,
            type_name: self.own_csharp_type(),
            call_name,
            receiver_variable: RefCell::new(None),
        }
    }

    /// The expression the member is called on: a type name for static members, the extension
    /// method's first argument, or a receiver variable declared the first time it is needed.
    fn receiver_name(&self, site: &CallSite, builder: &mut Builder) -> String {
        if let Some(receiver_name) = &site.extension_receiver {
            receiver_name.clone()
        } else if let Some(generic_self) = &site.generic_self {
            generic_self.first.clone()
        } else if site.is_static {
            site.type_name.clone()
        } else {
            let receiver_name = site
                .receiver_variable
                .borrow_mut()
                .get_or_insert_with(|| self.receiver(builder))
                .clone();

            match &site.explicit {
                Some((iface, _)) => format!("(({iface}){receiver_name})"),
                None => receiver_name,
            }
        }
    }

    fn constructor_call(&self, site: &CallSite, builder: &mut Builder) {
        let variable = builder.unique(&camel(&self.simple()));
        builder.names.insert(variable.clone());
        builder.lines.push(format!(
            "var {variable} = new {}({});",
            site.type_name,
            site.joined_arguments()
        ));
        self.show_new(builder, &variable);
    }

    fn method_call(&self, site: &CallSite, builder: &mut Builder) {
        let member = site.member;
        let call_name = &site.call_name;
        let receiver_name = self.receiver_name(site, builder);
        let call = format!(
            "{receiver_name}.{call_name}{}({})",
            self.explicit_type_args(member),
            site.joined_arguments()
        );
        let call = if member.signature.contains(" async ")
            || member
                .return_type
                .as_deref()
                .is_some_and(|return_type_name| {
                    return_type_name.starts_with("System.Threading.Tasks.Task")
                        || return_type_name.starts_with("System.Threading.Tasks.ValueTask")
                }) {
            format!("await {call}")
        } else {
            call
        };

        if member.return_type.is_some()
            && !member
                .return_type
                .as_deref()
                .is_some_and(|return_type_name| {
                    return_type_name == "System.Threading.Tasks.Task"
                        || return_type_name == "System.Threading.Tasks.ValueTask"
                })
        {
            let result_variable = builder.unique(&Self::result_variable_base(member, call_name));
            builder
                .lines
                .push(format!("var {result_variable} = {call};"));
            self.show(builder, &result_variable, member.return_type.as_deref());
        } else {
            builder.lines.push(format!("{call};"));
        }

        // Show what the call changed: the receiver, or an array it filled.
        if site.has_plain_receiver()
            && (member.return_type.is_none() || is_mutator(call_name))
            && let Some(receiver_name) = site.receiver_variable.borrow().as_deref()
        {
            Self::show_contents(builder, receiver_name, &site.type_name);
        }

        if is_mutator(call_name) {
            for (name, csharp_type) in &site.local_arguments {
                if csharp_type.ends_with("[]") {
                    Self::show_contents(builder, name, csharp_type);
                }
            }
        }
    }

    /// The name for the variable that holds a method's result. Factory-style methods are
    /// named after what they return: `var hashSet = ImmutableHashSet.Create(1);`.
    fn result_variable_base(member: &EcmaMember, call_name: &str) -> String {
        let factory = [
            "Create", "From", "Parse", "Open", "Build", "New", "Clone", "Copy",
        ]
        .iter()
        .any(|prefix| call_name.starts_with(prefix));
        let base = match member
            .return_type
            .as_deref()
            .filter(|_| factory)
            .and_then(|return_type_name| sig::type_refs(return_type_name).last().cloned())
        {
            Some((short, _)) if primitive_keyword(&format!("System.{short}")).is_none() => {
                camel(&short)
            }
            _ => result_name(call_name),
        };

        if base.len() > 24 {
            "result".to_string()
        } else {
            base
        }
    }

    fn property_call(&self, site: &CallSite, builder: &mut Builder) -> Option<()> {
        let member = site.member;
        let call_name = &site.call_name;
        let arguments = &site.arguments;

        if member.signature.contains("this[") && arguments.is_empty() {
            return None; // indexer whose parameters are missing from the source data
        }

        let receiver_name = self.receiver_name(site, builder);
        let is_indexer =
            member.signature.contains("this[") || (call_name == "Item" && !arguments.is_empty());
        let access = if is_indexer {
            format!("{receiver_name}[{}]", site.joined_arguments())
        } else {
            format!("{receiver_name}.{call_name}")
        };
        let has_get = member.signature.contains("get;");
        let has_set = member.signature.contains("set;");

        if has_get {
            let variable = builder.unique(&if is_indexer {
                "item".to_string()
            } else {
                result_name(call_name)
            });
            builder.lines.push(format!("var {variable} = {access};"));
            self.show(builder, &variable, member.return_type.as_deref());
        } else if has_set {
            let csharp_type =
                self.to_csharp_type(member.return_type.as_deref()?, &member.signature);
            let argument = self.value(
                &csharp_type,
                member.return_type.as_deref(),
                &member.name,
                builder,
            );
            let name = builder.unique("newValue");
            builder.declare(&csharp_type, &name, argument);
            builder.lines.push(format!("{access} = {name};"));
        } else {
            return None;
        }

        Some(())
    }

    fn field_access(&self, site: &CallSite, builder: &mut Builder) {
        let receiver_name = self.receiver_name(site, builder);
        let call_name = &site.call_name;
        let variable = builder.unique(&result_name(call_name));
        builder
            .lines
            .push(format!("var {variable} = {receiver_name}.{call_name};"));
        let field_type = if self.ecma_type.kind == TypeKind::Enum {
            None
        } else {
            site.member.return_type.as_deref()
        };
        self.show(builder, &variable, field_type);
    }

    fn event_subscription(&self, site: &CallSite, builder: &mut Builder) -> Option<()> {
        let receiver_name = self.receiver_name(site, builder);
        let handler_type = site.member.return_type.as_deref().map_or_else(
            || "EventHandler".into(),
            |handler| self.to_csharp_type(handler, ""),
        );
        let base = generic_args(&handler_type).0;
        let handler = if base.ends_with("EventHandler") {
            "(sender, e) => { }".to_string()
        } else {
            self.value(&handler_type, None, "handler", builder)?
        };
        builder
            .lines
            .push(format!("{receiver_name}.{} += {handler};", site.call_name));

        Some(())
    }

    fn operator_call(&self, site: &CallSite, builder: &mut Builder) -> Option<()> {
        let member = site.member;
        let arguments = &site.arguments;
        let operator_name = member.name.trim_start_matches("op_");
        let checked = operator_name.starts_with("Checked");
        let operator_name = operator_name.trim_start_matches("Checked");
        let binary_operator = binary_operator(operator_name);
        let unary_operator = unary_operator(operator_name);
        let wrap = |expression: String| {
            if checked {
                format!("checked({expression})")
            } else {
                expression
            }
        };
        let result_variable = builder.unique("result");

        if !binary_operator.is_empty() && arguments.len() == 2 {
            builder.lines.push(format!(
                "var {result_variable} = {};",
                wrap(format!(
                    "{} {binary_operator} {}",
                    arguments[0], arguments[1]
                ))
            ));
        } else if !unary_operator.is_empty() && arguments.len() == 1 {
            builder.lines.push(format!(
                "var {result_variable} = {};",
                wrap(format!("{unary_operator}{}", arguments[0]))
            ));
        } else if (operator_name == "Implicit" || operator_name == "Explicit")
            && arguments.len() == 1
        {
            let target = self.to_csharp_type(member.return_type.as_deref()?, &member.signature);

            if operator_name == "Implicit" {
                builder
                    .lines
                    .push(format!("{target} {result_variable} = {};", arguments[0]));
            } else {
                builder.lines.push(format!(
                    "var {result_variable} = {};",
                    wrap(format!("({target}){}", arguments[0]))
                ));
            }
        } else {
            return None;
        }

        Some(())
    }

    /// Wrap the lines written since `call_start` in `try { ... } catch (Exception ex) { ... }`,
    /// printing what the documented exception says.
    /// Whether `Console.WriteLine` of a value of this type says something useful.
    fn printable(&self, csharp_type: &str, full: &str) -> bool {
        matches!(
            csharp_type,
            "int"
                | "long"
                | "short"
                | "uint"
                | "ulong"
                | "ushort"
                | "byte"
                | "sbyte"
                | "nint"
                | "nuint"
                | "double"
                | "float"
                | "decimal"
                | "bool"
                | "char"
                | "string"
                | "TimeSpan"
                | "DateTime"
                | "DateTimeOffset"
                | "DateOnly"
                | "TimeOnly"
                | "Guid"
                | "Version"
                | "StringBuilder"
                | "Uri"
                | "BigInteger"
                | "Complex"
                | "Index"
                | "Range"
                | "Half"
                | "Int128"
                | "UInt128"
                | "Rune"
                | "IPAddress"
                | "FileInfo"
                | "DirectoryInfo"
        ) || csharp_type.starts_with("KeyValuePair<")
            || self.kind_of(full) == Some(TypeKind::Enum)
    }

    /// Print a result: the value itself, or its items joined for collections.
    fn show(&self, builder: &mut Builder, variable: &str, type_name: Option<&str>) {
        let Some(mut type_name) = type_name else {
            return;
        };
        type_name = type_name.trim_end_matches(['?', '&']);
        // `await` already unwrapped the task.
        for prefix in [
            "System.Threading.Tasks.Task<",
            "System.Threading.Tasks.ValueTask<",
        ] {
            if let Some(inner) = type_name
                .strip_prefix(prefix)
                .and_then(|rest| rest.strip_suffix('>'))
            {
                type_name = inner;
            }
        }

        let used = self.used_namespaces.borrow().clone();
        let csharp_type = self.to_csharp_type(type_name, "");
        let csharp_type = csharp_type.trim_end_matches('?');

        if self.printable(csharp_type, type_name) {
            builder
                .lines
                .push(format!("Console.WriteLine({variable});"));
        } else if is_joinable_collection(csharp_type) {
            builder.lines.push(format!(
                "Console.WriteLine(string.Join(\", \", {variable}));"
            ));
        } else {
            *self.used_namespaces.borrow_mut() = used;
        }
    }

    /// Print the items of a collection (or the text of a builder) after it changed.
    fn show_contents(builder: &mut Builder, variable: &str, csharp_type: &str) {
        if is_joinable_collection(csharp_type) {
            builder.lines.push(format!(
                "Console.WriteLine(string.Join(\", \", {variable}));"
            ));
        } else if csharp_type == "StringBuilder" {
            builder
                .lines
                .push(format!("Console.WriteLine({variable});"));
        }
    }

    /// After a constructor: the new object's contents, or one telling property.
    fn show_new(&self, builder: &mut Builder, variable: &str) {
        let csharp_type = self.own_csharp_type();

        if is_joinable_collection(&csharp_type) || csharp_type == "StringBuilder" {
            return Self::show_contents(builder, variable, &csharp_type);
        }

        for name in [
            "Count", "Length", "Name", "Value", "Key", "Message", "IsEmpty",
        ] {
            let prop = self.ecma_type.members.iter().find(|property| {
                property.kind == MemberKind::Property
                    && property.name == name
                    && property.signature.starts_with("public")
                    && !property.signature.contains("static ")
                    && property.signature.contains("get;")
            });

            if let Some(property) = prop
                && let Some(return_type_name) = property.return_type.as_deref()
            {
                let property_csharp_type =
                    self.to_csharp_type(return_type_name, &property.signature);

                if self.printable(&property_csharp_type, return_type_name) {
                    builder
                        .lines
                        .push(format!("Console.WriteLine({variable}.{name});"));

                    return;
                }
            }
        }
    }

    pub fn member_example(&self, member: &EcmaMember) -> Option<String> {
        self.used_namespaces.borrow_mut().clear();
        // An attribute's constructor is shown by applying the attribute. Its other members are
        // only read back through reflection, which is rare in everyday code.
        if self.attribute_short_name().is_some() && !member.signature.contains("static ") {
            return match member.kind {
                MemberKind::Constructor => self.attribute_example(Some(member)),
                _ => None,
            };
        }

        let builder = self.member_builder(member)?;

        self.done(builder, &member.name)
    }

    /// Pick the simplest public member of a kind, preferring non-generic, non-obsolete ones.
    fn simplest(&self, kind: MemberKind, instance: Option<bool>) -> Option<&EcmaMember> {
        self.ecma_type
            .members
            .iter()
            .filter(|member| {
                member.kind == kind
                    && !member.is_explicit_impl()
                    && member.signature.starts_with("public")
            })
            .filter(|member| {
                instance.is_none_or(|inst| inst != member.signature.contains("static "))
            })
            .filter(|member| {
                !matches!(
                    member.name.as_str(),
                    "Equals"
                        | "GetHashCode"
                        | "GetType"
                        | "ToString"
                        | "Finalize"
                        | "MemberwiseClone"
                        | "Deconstruct"
                )
            })
            .min_by_key(|member| {
                (
                    member.obsolete.is_some(),
                    member.signature.contains('<'),
                    member.param_types.len(),
                    member.name.len(),
                )
            })
    }

    /// The attribute name without its suffix (`GeneratedRegex`), or `None` if this type is not a usable attribute class.
    fn attribute_short_name(&self) -> Option<String> {
        let name = self.own_csharp_type();
        let short = name
            .strip_suffix("Attribute")
            .filter(|stem| !stem.is_empty())?;
        // `XAttribute` is an XML node, not an attribute, so follow the base types up to
        // `System.Attribute`. A base type outside the model is judged by its name.
        let mut base = self.ecma_type.base.clone();
        let derives = loop {
            match base.as_deref() {
                Some("System.Attribute") => break true,
                Some(ancestor) => match self.model.by_docid.get(ancestor) {
                    Some(&type_index) => base.clone_from(&self.model.types[type_index].base),
                    None => break ancestor.ends_with("Attribute"),
                },
                None => break false,
            }
        };
        let usable = derives
            && self.ecma_type.kind == TypeKind::Class
            && !short.contains('<')
            && !self.ecma_type.signature.contains("abstract ")
            && !self.ecma_type.signature.contains("static ");

        usable.then(|| short.to_string())
    }

    /// Attributes are applied, not constructed: `[JsonPropertyName("name")]` on a property.
    /// Uses `ctor`'s arguments, or the most readable public constructor. Attributes with one
    /// idiomatic use (`[GeneratedRegex]` on a partial property, `[Flags]` on a flags enum...)
    /// get that; the rest go on the first target their `[AttributeUsage]` allows.
    fn attribute_example(&self, ctor: Option<&EcmaMember>) -> Option<String> {
        let short = self.attribute_short_name()?;
        let mut builder = Builder::default();
        let args = self.attribute_arguments(&short, ctor, &mut builder)?;
        let attr = if args.is_empty() {
            format!("[{short}]")
        } else {
            format!("[{short}({})]", args.join(", "))
        };
        let code = match attribute_template(&short, &attr, &mut builder) {
            Some(code) => code,
            None => self.attribute_on_target(&attr)?,
        };
        builder.lines.push(code);

        self.done(builder, "")
    }

    /// The arguments of the attribute's constructor: those of `ctor`, or else of the public
    /// constructor that reads best.
    fn attribute_arguments(
        &self,
        short: &str,
        ctor: Option<&EcmaMember>,
        builder: &mut Builder,
    ) -> Option<Vec<String>> {
        // Only public constructors can be applied. Protected ones are for derived attributes.
        let ctors: Vec<&EcmaMember> = match ctor {
            Some(member) => vec![member],
            None => self.ecma_type.members.iter().collect(),
        }
        .into_iter()
        .filter(|member| {
            member.kind == MemberKind::Constructor && member.signature.starts_with("public")
        })
        .collect();
        // Attribute arguments must be constants: literals, enum members or `typeof(...)`.
        ctors
            .into_iter()
            .filter_map(|member| {
                member
                    .param_types
                    .iter()
                    .zip(&member.param_names)
                    .map(|(full, pname)| {
                        let csharp_type = self.to_csharp_type(full, &member.signature);
                        if let Some(known) = known_attribute_argument(short, pname) {
                            // Picked by hand, so it is already a valid attribute argument.
                            return Some(known);
                        }

                        let argument = self.value(&csharp_type, Some(full), pname, builder)?;
                        let constant = argument.starts_with(['"', '\'', '-', '@'])
                            || argument.starts_with(|ch: char| ch.is_ascii_digit())
                            || argument == "true"
                            || argument == "false"
                            || argument.starts_with("typeof(")
                            || self.kind_of(full) == Some(TypeKind::Enum);

                        constant.then_some(argument)
                    })
                    .collect::<Option<Vec<_>>>()
            })
            // Prefer one argument (`[Obsolete("...")]`), then none (`[Required]`), then more.
            .min_by_key(|candidate| (candidate.len() != 1, candidate.len()))
    }

    /// `attr` on the first target its `[AttributeUsage]` allows (none declared means all).
    fn attribute_on_target(&self, attr: &str) -> Option<String> {
        let usage = self
            .ecma_type
            .attribute_usage
            .as_deref()
            .unwrap_or("AttributeTargets.All");
        let allows = |target: &str| {
            usage.contains("AttributeTargets.All")
                || usage.contains(&format!("AttributeTargets.{target}"))
        };
        // Reading the attribute back through reflection gives the example something to print.
        let print_attributes = |target: &str, declaration: String| {
            format!(
                "foreach (var attribute in {target}.GetCustomAttributes(false))\n{{\n    Console.WriteLine(attribute.GetType().Name);\n}}\n\n{declaration}"
            )
        };

        Some(if allows("Property") {
            print_attributes(
                "typeof(Person).GetProperty(\"Name\")!",
                format!("class Person\n{{\n    {attr}\n    public string Name {{ get; set; }}\n}}"),
            )
        } else if allows("Method") {
            print_attributes(
                "typeof(OrderService).GetMethod(\"PlaceOrder\")!",
                format!(
                    "class OrderService\n{{\n    {attr}\n    public void PlaceOrder()\n    {{\n    }}\n}}"
                ),
            )
        } else if allows("Class") {
            print_attributes(
                "typeof(Person)",
                format!("{attr}\nclass Person\n{{\n    public string Name {{ get; set; }}\n}}"),
            )
        } else if allows("Constructor") {
            print_attributes(
                "typeof(Person).GetConstructor(Type.EmptyTypes)!",
                format!("class Person\n{{\n    {attr}\n    public Person()\n    {{\n    }}\n}}"),
            )
        } else if allows("Field") {
            print_attributes(
                "typeof(Counter).GetField(\"count\", System.Reflection.BindingFlags.NonPublic | System.Reflection.BindingFlags.Instance)!",
                format!("class Counter\n{{\n    {attr}\n    private int count;\n}}"),
            )
        } else if allows("Parameter") {
            format!(
                "class Greeter\n{{\n    public void Greet({attr} string name)\n    {{\n    }}\n}}"
            )
        } else if allows("Enum") {
            print_attributes(
                "typeof(Color)",
                format!("{attr}\nenum Color\n{{\n    Red,\n    Green,\n    Blue,\n}}"),
            )
        } else if allows("Struct") {
            print_attributes(
                "typeof(Point)",
                format!("{attr}\nstruct Point\n{{\n    public int X;\n    public int Y;\n}}"),
            )
        } else if allows("Interface") {
            print_attributes(
                "typeof(IShape)",
                format!("{attr}\ninterface IShape\n{{\n    double Area();\n}}"),
            )
        } else if allows("Delegate") {
            print_attributes(
                "typeof(Callback)",
                format!("{attr}\ndelegate int Callback(int value);"),
            )
        } else if allows("ReturnValue") {
            format!(
                "class Parser\n{{\n    [return: {}\n    public string Parse(string text) => text;\n}}",
                &attr[1..]
            )
        } else if allows("Event") {
            format!("class Button\n{{\n    {attr}\n    public event EventHandler Clicked;\n}}")
        } else if allows("GenericParameter") {
            format!("class Box<{attr} T>\n{{\n}}")
        } else if allows("Assembly") {
            format!("[assembly: {}", &attr[1..])
        } else if allows("Module") {
            format!("[module: {}", &attr[1..])
        } else {
            return None;
        })
    }

    pub fn type_example(&self) -> Option<String> {
        self.used_namespaces.borrow_mut().clear();

        if !substitutable(&self.ecma_type.signature) {
            return None;
        }

        let type_name = self.own_csharp_type();

        match self.ecma_type.kind {
            TypeKind::Enum => self.enum_example(&type_name),
            TypeKind::Delegate => self.delegate_example(&type_name),
            _ => self.other_type_example(&type_name, &self.simple()),
        }
    }

    /// `var color = Color.Red;` and a line that prints it.
    fn enum_example(&self, type_name: &str) -> Option<String> {
        let first = self
            .ecma_type
            .members
            .iter()
            .find(|member| member.kind == MemberKind::Field && member.name != "value__")?;
        let mut builder = Builder::default();
        let variable = camel(&self.simple());
        builder
            .lines
            .push(format!("var {variable} = {type_name}.{};", first.name));
        builder
            .lines
            .push(format!("Console.WriteLine({variable});"));

        self.done(builder, "")
    }

    /// A lambda assigned to the delegate type, then called with sample arguments.
    fn delegate_example(&self, type_name: &str) -> Option<String> {
        let sig_text = &self.ecma_type.signature;
        let list = param_list(sig_text)?;
        let pieces = split_top(list);
        let mut before = sig_text[..sig_text.find('(')?].trim_end();

        if before.ends_with('>') {
            // Drop the delegate's own generic parameter list: `Action<in T>`.
            before = &before[..before.rfind('<')?];
        }

        let words: Vec<&str> = before.split_whitespace().collect();
        let return_type = words.get(words.len().checked_sub(2)?)?;
        let ret_cs = self.to_csharp_type(return_type, sig_text);
        let mut builder = Builder::default();
        let body = if ret_cs == "void" {
            "{ }".to_string()
        } else {
            self.value(&ret_cs, None, "result", &mut builder)?
        };
        let lambda = format!("{} => {body}", lambda_params(pieces.len()));
        builder
            .lines
            .push(format!("{type_name} handler = {lambda};"));
        let mut args = Vec::new();

        for parameter in &pieces {
            let words: Vec<&str> = parameter
                .split_whitespace()
                .filter(|word| {
                    !matches!(*word, "in" | "ref" | "out" | "params" | "scoped" | "this")
                })
                .collect();
            let (pname, parameter_type_name) = (words.last()?, words[..words.len() - 1].join(" "));
            let csharp_type = self.to_csharp_type(&parameter_type_name, sig_text);
            let name = builder.unique(&safe_name(pname));
            let argument_value = self.value(&csharp_type, None, pname, &mut builder);
            builder.declare(&csharp_type, &name, argument_value);
            args.push(name);
        }

        if has_by_reference_parameter(&pieces) {
            return self.done(builder, "");
        }

        let call = format!("handler({})", args.join(", "));

        if ret_cs == "void" {
            builder.lines.push(format!("{call};"));
        } else {
            builder.lines.push(format!("var result = {call};"));
        }

        self.done(builder, "")
    }

    /// Classes, structs, interfaces and attributes: how the type is created or applied.
    fn other_type_example(&self, type_name: &str, simple: &str) -> Option<String> {
        if self.attribute_short_name().is_some() {
            return self.attribute_example(None);
        }

        let is_static_class = self.ecma_type.signature.contains("static class");
        let is_exception = simple.ends_with("Exception")
            && self.ecma_type.kind == TypeKind::Class
            && !self.ecma_type.signature.contains("abstract ");

        if is_exception {
            let msg_ctor = self.ecma_type.members.iter().any(|member| {
                member.kind == MemberKind::Constructor
                    && member.signature.starts_with("public")
                    && member.param_types == ["System.String"]
            });
            let argument = if msg_ctor {
                "\"Houston, we have a problem.\""
            } else {
                ""
            };

            if msg_ctor || self.has_default_ctor() {
                let mut builder = Builder::default();
                builder.lines.push(format!(
                    "try\n{{\n    throw new {type_name}({argument});\n}}\ncatch ({type_name} e)\n{{\n    Console.WriteLine(e.Message);\n}}"
                ));

                return self.done(builder, "");
            }
        }

        if !is_static_class
            && !self.ecma_type.signature.contains("abstract ")
            && self.ecma_type.kind != TypeKind::Interface
            && let Some(ctor) = self.simplest(MemberKind::Constructor, None)
            && let Some(mut builder) = self.member_builder(ctor)
        {
            let variable = camel(simple);

            if let Some(property) =
                self.simplest(MemberKind::Property, Some(true))
                    .filter(|property| {
                        !property.signature.contains("this[") && property.signature.contains("get;")
                    })
                && builder.names.contains(&variable)
                && builder.params.is_empty()
            {
                builder
                    .lines
                    .push(format!("Console.WriteLine({variable}.{});", property.name));
            }

            return self.done(builder, "");
        }

        // Static classes, interfaces and abstract types: show the simplest method, or else a property.
        let member = self
            .simplest(MemberKind::Method, None)
            .and_then(|member| self.member_builder(member).map(|builder| (member, builder)))
            .or_else(|| {
                self.simplest(MemberKind::Property, None)
                    .and_then(|member| self.member_builder(member).map(|builder| (member, builder)))
            });

        member.and_then(|(_, builder)| self.done(builder, ""))
    }
}

/// True when every `where` constraint in a signature is satisfied by our substitutes
/// (`int`, or `string` for `class`). Interface/base-type constraints are not.
fn substitutable(signature: &str) -> bool {
    let mut rest = signature;

    while let Some(keyword_start) = rest.find(" where ") {
        rest = &rest[keyword_start + 7..];
        let clause = rest.split(" where ").next().unwrap_or(rest);

        let Some((_, constraints)) = clause.split_once(':') else {
            continue;
        };
        let constraints = constraints.trim_end_matches(|constraint: char| {
            constraint == ';' || constraint == '{' || constraint.is_whitespace()
        });
        let ok = split_top(constraints).iter().all(|constraint| {
            matches!(
                constraint.as_str(),
                "struct"
                    | "class"
                    | "class?"
                    | "notnull"
                    | "unmanaged"
                    | "new()"
                    | "allows ref struct"
            ) || constraint.starts_with("IComparable")
                || constraint.starts_with("IEquatable")
        });

        if !ok {
            return false;
        }
    }

    true
}

/// Values short enough to pass directly as an argument.
fn inlinable(literal: &str) -> bool {
    !(literal.starts_with('[')
        || literal == "default"
        || literal.contains("=>")
        || literal.starts_with("new Dictionary")
        || literal.starts_with("new KeyValuePair"))
}

fn is_numeric_literal(digits: &str) -> bool {
    let digits = digits
        .trim_start_matches(['(', '-'])
        .trim_start_matches(|ch: char| ch.is_ascii_alphabetic())
        .trim_start_matches(')');

    digits.chars().next().is_some_and(|ch| ch.is_ascii_digit())
}

/// Integer literals typed so overload resolution picks the documented overload
/// (`1L` for `long`, `(byte)1` for `byte`, …).
fn typed_literal(csharp_type: &str, digits: &str) -> String {
    if !digits.chars().all(|ch| ch.is_ascii_digit()) {
        return digits.to_string();
    }

    match csharp_type {
        "long" => format!("{digits}L"),
        "uint" => format!("{digits}u"),
        "ulong" => format!("{digits}UL"),
        "short" | "ushort" | "byte" | "sbyte" | "nint" | "nuint" => {
            format!("({csharp_type}){digits}")
        }
        _ => digits.to_string(),
    }
}

/// Name a result after the member: `GetProperties` -> `properties`, `IsFixedSize` -> `isFixedSize`.
fn result_name(member_name: &str) -> String {
    if member_name == "ToString" {
        return "text".into();
    }

    let mut remaining = member_name;

    for prefix in ["Get", "To"] {
        if let Some(rest) = remaining.strip_prefix(prefix)
            && rest
                .chars()
                .next()
                .is_some_and(|ch| ch.is_ascii_uppercase())
        {
            remaining = rest;
        }
    }

    let name = camel(remaining);

    if name.is_empty() {
        "result".into()
    } else {
        name
    }
}

/// `System.Collections.Generic.ICollection<T>.Add` ->(`System.Collections.Generic.ICollection<T>`, `Add`).
fn split_explicit(name: &str) -> Option<(&str, &str)> {
    let mut depth = 0;
    let mut split = None;

    for (offset, ch) in name.char_indices() {
        match ch {
            '<' => depth += 1,
            '>' => depth -= 1,
            '.' if depth == 0 => split = Some(offset),
            _ => {}
        }
    }

    let offset = split?;

    Some((&name[..offset], &name[offset + 1..]))
}

/// ECMA member names carry generic parameters: `GetFieldValue<T>` -> `GetFieldValue`.
fn base_name(name: &str) -> &str {
    name.split('<').next().unwrap_or(name)
}

fn has_by_reference_parameter(pieces: &[String]) -> bool {
    pieces.iter().any(|parameter| {
        parameter
            .split_whitespace()
            .any(|word| word == "out" || word == "ref")
    })
}

/// Collections whose items `string.Join` can list.
fn is_joinable_collection(csharp_type: &str) -> bool {
    if let Some(elem) = csharp_type.strip_suffix("[]") {
        return !elem.is_empty() && !elem.contains('[');
    }

    if csharp_type.ends_with(".KeyCollection") || csharp_type.ends_with(".ValueCollection") {
        return true;
    }

    let (base, args) = generic_args(csharp_type);
    !args.is_empty()
        && matches!(
            base,
            "IEnumerable"
                | "IOrderedEnumerable"
                | "IList"
                | "ICollection"
                | "IReadOnlyList"
                | "IReadOnlyCollection"
                | "ISet"
                | "IReadOnlySet"
                | "List"
                | "HashSet"
                | "SortedSet"
                | "Queue"
                | "Stack"
                | "LinkedList"
                | "Collection"
                | "ReadOnlyCollection"
                | "ImmutableArray"
                | "ImmutableList"
                | "ImmutableHashSet"
                | "ImmutableSortedSet"
                | "ImmutableQueue"
                | "ImmutableStack"
                | "Dictionary"
                | "IDictionary"
                | "IReadOnlyDictionary"
                | "SortedDictionary"
                | "SortedList"
                | "ImmutableDictionary"
                | "ConcurrentQueue"
                | "ConcurrentStack"
                | "ConcurrentBag"
                | "ConcurrentDictionary"
        )
}

/// Methods that change their receiver or the array they are given.
fn is_mutator(name: &str) -> bool {
    [
        "Add",
        "Insert",
        "Remove",
        "Clear",
        "Push",
        "Pop",
        "Enqueue",
        "Dequeue",
        "Sort",
        "Reverse",
        "Append",
        "Prepend",
        "Replace",
        "Union",
        "Except",
        "Intersect",
        "SymmetricExcept",
        "Fill",
        "Copy",
        "Resize",
        "Trim",
        "Swap",
        "Shuffle",
        "Read",
    ]
    .iter()
    .any(|prefix| name.starts_with(prefix))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::NamespaceEntry;
    use std::collections::HashMap;
    use std::path::PathBuf;

    /// A model with no types, only the given namespaces (enough to generate one example).
    fn test_model(namespaces: &[&str]) -> Model {
        Model {
            moniker: "net-10.0".into(),
            xml_root: PathBuf::default(),
            types: Vec::new(),
            namespaces: namespaces
                .iter()
                .map(|name| ((*name).to_string(), NamespaceEntry::default()))
                .collect(),
            links: HashMap::default(),
            by_docid: HashMap::default(),
            missing_files: 0,
        }
    }

    #[test]
    fn modifiers() {
        assert_eq!(
            param_modifiers(
                "public static bool TryParse (string? s, out int result);",
                2
            ),
            vec!["", "out"]
        );
        assert_eq!(
            param_modifiers(
                "public static TSource First<TSource> (this System.Collections.Generic.IEnumerable<TSource> source);",
                1
            ),
            vec!["this"]
        );
        assert_eq!(
            param_modifiers("public T this[int index] { get; set; }", 1),
            vec![""]
        );
    }

    #[test]
    fn helpers() {
        assert_eq!(camel("HttpClient"), "httpClient");
        assert_eq!(camel("IEnumerable"), "enumerable");
        assert_eq!(camel("String"), "stringValue");
        assert_eq!(
            split_top("int a, Dictionary<int, string> b"),
            vec!["int a", "Dictionary<int, string> b"]
        );
        assert_eq!(
            generic_args("Func<int, bool>"),
            ("Func", vec!["int".to_string(), "bool".to_string()])
        );
        assert!(is_generic_param("TKey") && is_generic_param("T") && !is_generic_param("TimeSpan"));
    }

    #[test]
    fn collections_are_listed_and_mutators_known() {
        assert!(is_joinable_collection("int[]"));
        assert!(is_joinable_collection("List<int>"));
        assert!(is_joinable_collection(
            "Dictionary<string, int>.KeyCollection"
        ));
        assert!(!is_joinable_collection("string"));
        assert!(!is_joinable_collection("int[][]"));
        assert!(is_mutator("RemoveAt") && is_mutator("CopyTo"));
        assert!(!is_mutator("IndexOf"));
        assert!(is_mutator("Sort"));
    }

    #[test]
    fn lambdas_do_something_visible() {
        assert_eq!(ExampleGenerator::predicate("int", false), "x => x > 1");
        assert_eq!(ExampleGenerator::predicate("int", true), "x => x > 99");
        assert_eq!(
            ExampleGenerator::func_lambda(&["string".into()], "int").as_deref(),
            Some("x => x.Length")
        );
    }

    #[test]
    fn attributes_are_applied_not_constructed() {
        let text = include_str!("../tests/fixtures/JsonPropertyNameAttribute.xml");
        let ns = "System.Text.Json.Serialization";
        let members =
            ["M:System.Text.Json.Serialization.JsonPropertyNameAttribute.#ctor(System.String)"]
                .into_iter()
                .map(String::from)
                .collect();
        let ecma_type = crate::ecma::parse_type(text, "net-10.0", ns, &members).unwrap();
        let model = test_model(&[ns]);
        assert_eq!(
            ExampleGenerator::new(&model, &ecma_type)
                .type_example()
                .unwrap(),
            "using System;\nusing System.Text.Json.Serialization;\n\nnamespace Examples;\n\npublic class JsonPropertyNameAttributeExample\n{\n    public static void Main()\n    {\n        foreach (var attribute in typeof(Person).GetProperty(\"Name\")!.GetCustomAttributes(false))\n        {\n            Console.WriteLine(attribute.GetType().Name);\n        }\n    }\n}\n\nclass Person\n{\n    [JsonPropertyName(\"name\")]\n    public string Name { get; set; }\n}"
        );
    }

    #[test]
    fn explicit_interface_members_keep_only_their_own_name() {
        let xml = r#"<Type Name="Dictionary&lt;TKey,TValue&gt;" FullName="System.Collections.Generic.Dictionary`2">
  <TypeSignature Language="C#" Value="public class Dictionary&lt;TKey,TValue&gt;" />
  <TypeSignature Language="DocId" Value="T:System.Collections.Generic.Dictionary`2" />
  <Members />
</Type>"#;
        let ecma_type = crate::ecma::parse_type(
            xml,
            "net-10.0",
            "System.Collections.Generic",
            &Default::default(),
        )
        .unwrap();
        let model = test_model(&[]);
        let generator = ExampleGenerator::new(&model, &ecma_type);

        assert_eq!(
            generator.class_name(
                "System.Collections.Generic.ICollection<System.Collections.Generic.KeyValuePair<TKey,TValue>>.Contains"
            ),
            "DictionaryContainsExample"
        );
        assert_eq!(generator.class_name("Add"), "DictionaryAddExample");
    }

    #[test]
    fn parse_examples_use_input_that_parses() {
        let xml = r#"<Type Name="Int32" FullName="System.Int32">
  <TypeSignature Language="C#" Value="public readonly struct Int32" />
  <TypeSignature Language="DocId" Value="T:System.Int32" />
  <Members>
    <Member MemberName="Parse">
      <MemberSignature Language="C#" Value="public static int Parse (string s);" />
      <MemberSignature Language="DocId" Value="M:System.Int32.Parse(System.String)" />
      <MemberType>Method</MemberType>
      <ReturnValue><ReturnType>System.Int32</ReturnType></ReturnValue>
      <Parameters><Parameter Name="s" Type="System.String" /></Parameters>
      <Docs />
    </Member>
  </Members>
</Type>"#;
        let members = ["M:System.Int32.Parse(System.String)".to_string()].into();
        let ecma_type = crate::ecma::parse_type(xml, "net-10.0", "System", &members).unwrap();
        let model = test_model(&[]);
        let code = ExampleGenerator::new(&model, &ecma_type)
            .member_example(&ecma_type.members[0])
            .unwrap();
        assert!(code.contains(r#"Int32.Parse("42")"#), "{code}");
    }

    #[test]
    fn generated_regex_goes_on_a_partial_property() {
        let xml = r#"<Type Name="GeneratedRegexAttribute" FullName="System.Text.RegularExpressions.GeneratedRegexAttribute">
  <TypeSignature Language="C#" Value="public sealed class GeneratedRegexAttribute : Attribute" />
  <TypeSignature Language="DocId" Value="T:System.Text.RegularExpressions.GeneratedRegexAttribute" />
  <Base><BaseTypeName>System.Attribute</BaseTypeName></Base>
  <Members>
    <Member MemberName=".ctor">
      <MemberSignature Language="C#" Value="public GeneratedRegexAttribute (string pattern);" />
      <MemberSignature Language="DocId" Value="M:System.Text.RegularExpressions.GeneratedRegexAttribute.#ctor(System.String)" />
      <MemberType>Constructor</MemberType>
      <Parameters><Parameter Name="pattern" Type="System.String" /></Parameters>
      <Docs />
    </Member>
  </Members>
</Type>"#;
        let ns = "System.Text.RegularExpressions";
        let members = [
            "M:System.Text.RegularExpressions.GeneratedRegexAttribute.#ctor(System.String)"
                .to_string(),
        ]
        .into();
        let ecma_type = crate::ecma::parse_type(xml, "net-10.0", ns, &members).unwrap();
        let model = test_model(&[ns]);
        let generator = ExampleGenerator::new(&model, &ecma_type);
        let code = generator.type_example().unwrap();
        assert!(
            code.contains(
                "[GeneratedRegex(@\"\\d+\")]\n    internal static partial Regex Digits { get; }"
            ),
            "{code}"
        );
        // The constructor is shown applied, never with `new`.
        assert_eq!(
            generator.member_example(&ecma_type.members[0]).unwrap(),
            code
        );
    }
}

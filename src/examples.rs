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
use std::cell::{Cell, RefCell};
use std::collections::BTreeSet;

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
        (2..)
            .map(|suffix| format!("{base}{suffix}"))
            .find(|candidate| !self.names.contains(candidate))
            .unwrap()
    }

    fn finish(self, extra: BTreeSet<String>) -> String {
        let mut output = String::new();
        let mut usings: BTreeSet<String> = self
            .usings
            .iter()
            .map(std::string::ToString::to_string)
            .collect();
        usings.extend(
            extra
                .into_iter()
                .filter(|namespace| namespace != "System" && !namespace.is_empty()),
        );

        for namespace in &usings {
            output.push_str(&format!("using {namespace};\n"));
        }

        if !usings.is_empty() {
            output.push('\n');
        }

        if self.params.is_empty() && self.generic.is_none() {
            output.push_str(&self.lines.join("\n"));
        } else {
            let parameters: Vec<String> = self
                .params
                .iter()
                .map(|(t, n)| format!("{t} {n}"))
                .collect();
            let is_async = self.lines.iter().any(|line| line.contains("await "));
            let return_type = if is_async { "async Task" } else { "void" };
            let (type_parameters, where_clauses) = match &self.generic {
                Some((type_parameter_list, where_clause)) => (
                    format!("<{type_parameter_list}>"),
                    format!("\n    {where_clause}"),
                ),
                None => (String::new(), String::new()),
            };
            output.push_str(&format!(
                "{return_type} Example{type_parameters}({}){where_clauses}\n{{\n",
                parameters.join(", ")
            ));

            for line in &self.lines {
                if line.is_empty() {
                    output.push('\n');
                }

                for indented_line in line.lines() {
                    output.push_str("    ");
                    output.push_str(indented_line);
                    output.push('\n');
                }
            }

            output.push('}');
        }

        output
    }
}

pub struct ExampleGenerator<'a> {
    model: &'a Model,
    ecma_type: &'a EcmaType,
    /// Namespaces referenced by the example being generated; they become using directives.
    used_namespaces: RefCell<BTreeSet<String>>,
    /// Generic parameters kept as type parameters (not substituted), for static abstract members.
    kept_type_parameters: RefCell<BTreeSet<String>>,
    /// Whether instance receivers start with data (off for the empty-collection edge case).
    seed: Cell<bool>,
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

/// Top-level generic arguments: `Func<int, bool>` -> (`Func`, [`int`, `bool`]).
fn generic_args(csharp_type: &str) -> (&str, Vec<String>) {
    match (csharp_type.find('<'), csharp_type.rfind('>')) {
        (Some(open), Some(builder)) if builder > open && builder == csharp_type.len() - 1 => (
            &csharp_type[..open],
            split_top(&csharp_type[open + 1..builder]),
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
            seed: Cell::new(true),
        }
    }

    /// Render the builder, adding using directives for the type's own namespace
    /// and every namespace referenced while generating.
    fn done(&self, builder: Builder) -> String {
        let mut namespaces = std::mem::take(&mut *self.used_namespaces.borrow_mut());
        namespaces.insert(self.ecma_type.namespace.clone());
        // Only real namespaces: a nested type written `System.Environment.SpecialFolder`
        // would otherwise produce `using System.Environment;`.
        namespaces.retain(|namespace| self.model.namespaces.contains_key(namespace));

        builder.finish(namespaces)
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
            (Some(open), Some(builder)) if builder > open => split_top(&name[open + 1..builder])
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
                    clause.push_str(&format!(", {iface}"));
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

        let int_lit = || {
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
        };
        let literal = match csharp_type {
            "int" | "long" | "short" | "uint" | "ulong" | "ushort" | "byte" | "sbyte" | "nint"
            | "nuint" => int_lit().to_string(),
            "double" => "1.5".into(),
            "float" => "1.5f".into(),
            "decimal" => "1.5m".into(),
            "bool" => "true".into(),
            "char" => "'a'".into(),
            "object" => "new object()".into(),
            "string" => {
                let sample = self.parse_sample();

                if let Some((text, _)) = sample.filter(|_| {
                    matches!(
                        lname.as_str(),
                        "s" | "input"
                            | "value"
                            | "text"
                            | "str"
                            | "utf8text"
                            | "ipstring"
                            | "ipspan"
                    )
                }) {
                    format!("\"{text}\"")
                } else if let Some((_, format)) =
                    sample.filter(|(_, f)| !f.is_empty() && lname == "format")
                {
                    format!("\"{format}\"")
                } else if lname == "message" {
                    "\"Something went wrong.\"".into()
                } else if lname.contains("searchpattern") {
                    "\"*.txt\"".into()
                } else if lname == "pattern" {
                    "@\"\\d+\"".into()
                } else if lname == "json" {
                    "\"{\\\"name\\\":\\\"Alice\\\"}\"".into()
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
                    "\"name\"".into()
                } else {
                    "\"text\"".into()
                }
            }
            "TimeSpan" => "TimeSpan.FromSeconds(1)".into(),
            "DateTime" => "DateTime.Now".into(),
            "DateTimeOffset" => "DateTimeOffset.Now".into(),
            "DateOnly" => "DateOnly.FromDateTime(DateTime.Today)".into(),
            "TimeOnly" => "TimeOnly.FromDateTime(DateTime.Now)".into(),
            "Guid" => "Guid.NewGuid()".into(),
            "Int128" | "UInt128" => int_lit().to_string(),
            "Half" => "(Half)1.5".into(),
            "NFloat" => "(NFloat)1.5".into(),
            "Complex" => "new Complex(1, 2)".into(),
            "HashAlgorithmName" => "HashAlgorithmName.SHA256".into(),
            "Type" => "typeof(int)".into(),
            "Version" => "new Version(1, 0)".into(),
            "Uri" => "new Uri(\"https://example.com\")".into(),
            "Random" => "Random.Shared".into(),
            "Exception" => "new Exception(\"Something went wrong.\")".into(),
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
                "new StringBuilder(\"text\")".into()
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
                "new StringReader(\"text\")".into()
            }
            "TextWriter" | "StringWriter" => {
                builder.usings.insert("System.IO");
                "new StringWriter()".into()
            }
            _ => String::new(),
        };

        if !literal.is_empty() {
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

        match (base, args.len()) {
            ("Vector64" | "Vector128" | "Vector256" | "Vector512" | "Vector", 1) => {
                let element_value = self.value(&args[0], None, name, builder)?;

                return Some(if base == "Vector" {
                    format!("new Vector<{}>({element_value})", args[0])
                } else {
                    format!("{base}.Create<{}>({element_value})", args[0])
                });
            }
            ("ReadOnlySpan", 1) if args[0] == "byte" && lname.starts_with("utf8") => {
                return Some(format!("{}u8", self.value("string", None, name, builder)?));
            }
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
                    return self.value("string", None, name, builder);
                }

                return self.collection(&args[0], name, builder);
            }
            ("Memory" | "ReadOnlyMemory" | "ArraySegment", 1) => {
                let items = self.collection(&args[0], name, builder)?;

                return Some(format!(
                    "new {}[] {{ {} }}",
                    args[0],
                    items.trim_start_matches('[').trim_end_matches(']')
                ));
            }
            ("Dictionary" | "IDictionary" | "IReadOnlyDictionary", 2) => {
                let key_value = self.value(&args[0], None, "key", builder)?;
                let item_value = self.value(&args[1], None, "value", builder)?;

                return Some(format!(
                    "new Dictionary<{}, {}> {{ [{key_value}] = {item_value} }}",
                    args[0], args[1]
                ));
            }
            ("KeyValuePair", 2) => {
                let key_value = self.value(&args[0], None, "key", builder)?;
                let item_value = self.value(&args[1], None, "value", builder)?;

                return Some(format!(
                    "new KeyValuePair<{}, {}>({key_value}, {item_value})",
                    args[0], args[1]
                ));
            }
            ("Task" | "ValueTask", 1) => {
                let result_value = self.value(&args[0], None, name, builder)?;

                return Some(if base == "Task" {
                    format!("Task.FromResult({result_value})")
                } else {
                    format!("ValueTask.FromResult({result_value})")
                });
            }
            ("Nullable", 1) => return self.value(&args[0], None, name, builder),
            ("IComparer" | "Comparer", 1) => return Some(format!("Comparer<{}>.Default", args[0])),
            ("IEqualityComparer" | "EqualityComparer", 1) => {
                return Some(format!("EqualityComparer<{}>.Default", args[0]));
            }
            ("Func", arity) if arity >= 1 => {
                if let Some(lambda) = Self::func_lambda(&args[..arity - 1], &args[arity - 1]) {
                    return Some(lambda);
                }

                let return_type = self.value(&args[arity - 1], None, "result", builder)?;

                return Some(format!("{} => {return_type}", lambda_params(arity - 1)));
            }
            ("Action", arity) => return Some(format!("{} => {{ }}", lambda_params(arity))),
            ("Predicate", 1) => return Some(Self::predicate(&args[0], false)),
            ("Comparison", 1) => {
                return Some(match args[0].as_str() {
                    "int" | "string" => "(x, y) => y.CompareTo(x)".into(),
                    _ => "(x, y) => 0".into(),
                });
            }
            ("Converter", 2) => {
                if let Some(lambda) = Self::func_lambda(&args[..1], &args[1]) {
                    return Some(lambda);
                }

                let return_type = self.value(&args[1], None, "result", builder)?;

                return Some(format!("x => {return_type}"));
            }
            ("EventHandler", 1) => return Some("(sender, e) => { }".into()),
            _ => {}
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
            && let Some((_, format)) = self.parse_sample().filter(|(_, f)| !f.is_empty())
        {
            return Some(format!("[\"{format}\"]"));
        }

        if elem == "string" {
            return Some("[\"a\", \"b\", \"c\"]".into());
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
        if !self.seed.get()
            || self.ecma_type.signature.contains("abstract ")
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
                "string" => Some((csharp_type, [r#""a""#, r#""b""#, r#""c""#])),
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
            ("string", false) => r#"x => x == "b""#.into(),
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
                (["int", "int"], "int") => "(x, y) => x + y",
                (["string", "string"], "string") => "(x, y) => x + y",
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

    fn member_builder(&self, member: &EcmaMember, edge: Option<&Edge>) -> Option<Builder> {
        self.kept_type_parameters.borrow_mut().clear();

        if member.param_names.len() != member.param_types.len() {
            return None;
        }

        // An explicit implementation uses the interface's parameter names, which differ from the docs.
        if edge.is_some() && member.is_explicit_impl() {
            return None;
        }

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
            generic_self = Some((
                type_parameters.join(", "),
                where_clauses,
                type_parameters[0].clone(),
            ));
        }

        if member.param_types.iter().any(|parameter_type| {
            parameter_type.contains('*')
                || parameter_type.contains("TypedReference")
                || parameter_type.contains("ArgIterator")
                || parameter_type.contains("RuntimeArgumentHandle")
        }) || member.signature.contains("__arglist")
            || member
                .return_type
                .as_deref()
                .is_some_and(|return_type_name| return_type_name.contains('*'))
        {
            return None;
        }

        let mut builder = Builder::default();

        if let Some((type_parameters, where_clauses, _)) = &generic_self {
            builder.generic = Some((type_parameters.clone(), where_clauses.clone()));
        }

        let mods = param_modifiers(&member.signature, member.param_types.len());
        let is_static = member.signature.contains("static ")
            || member.signature.contains(" const ")
            || self.ecma_type.kind == TypeKind::Enum;
        let mut args = Vec::new();
        let mut ext_receiver = None;
        // `out` variables and local arguments, printed after the call.
        let mut outs: Vec<(String, String)> = Vec::new();
        let mut locals: Vec<(String, String)> = Vec::new();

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
                args.push(format!("out var {name}"));
                outs.push((name, full.clone()));
                continue;
            }

            let mut argument = self.value(&csharp_type, Some(full), pname, &mut builder);

            if let Some(edge_case) = edge
                && edge_case.param.as_deref() == Some(pname.as_str())
            {
                argument = Self::edge_value(edge_case.kind, &csharp_type).or(argument);
            }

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
                args.push(if named && !is_indexer {
                    format!("{name}: {literal}")
                } else {
                    literal
                });
                continue;
            }

            if argument.is_some() {
                locals.push((name.clone(), csharp_type.clone()));
            }

            builder.declare(&csharp_type, &name, argument);

            match modifier {
                "ref" => args.push(format!("ref {name}")),
                "this" if index == 0 => ext_receiver = Some(name),
                _ => args.push(name),
            }
        }

        let type_name = self.own_csharp_type();
        // One receiver variable per example, declared the first time it is needed.
        let recv_name: RefCell<Option<String>> = RefCell::new(None);
        let receiver = |builder: &mut Builder| -> String {
            if let Some(receiver_name) = &ext_receiver {
                receiver_name.clone()
            } else if let Some((_, _, first)) = &generic_self {
                first.clone()
            } else if is_static {
                type_name.clone()
            } else {
                let receiver_name = recv_name
                    .borrow_mut()
                    .get_or_insert_with(|| self.receiver(builder))
                    .clone();

                match &explicit {
                    Some((iface, _)) => format!("(({iface}){receiver_name})"),
                    None => receiver_name,
                }
            }
        };
        let plain_receiver = ext_receiver.is_none()
            && generic_self.is_none()
            && explicit.is_none()
            && !is_static
            && member.kind != MemberKind::Constructor;
        // Declared before the call, so setup and call can be told apart (and, for an edge
        // case, the receiver stays outside the `try` block).
        if plain_receiver {
            receiver(&mut builder);
        }

        let call_start = builder.lines.len();
        // Member name as written at the call site.
        let mname: String = explicit
            .as_ref()
            .map_or_else(|| base_name(&member.name).to_string(), |(_, n)| n.clone());
        let joined = args.join(", ");

        match member.kind {
            MemberKind::Constructor => {
                let variable = builder.unique(&camel(&self.simple()));
                builder.names.insert(variable.clone());
                builder
                    .lines
                    .push(format!("var {variable} = new {type_name}({joined});"));
                self.show_new(&mut builder, &variable);
            }
            MemberKind::Method => {
                let receiver_name = receiver(&mut builder);
                let call = format!(
                    "{receiver_name}.{mname}{}({joined})",
                    self.explicit_type_args(member)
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
                    // Factory-style methods are named after what they return: `var hashSet = ImmutableHashSet.Create(1);`
                    let factory = [
                        "Create", "From", "Parse", "Open", "Build", "New", "Clone", "Copy",
                    ]
                    .iter()
                    .any(|prefix| mname.starts_with(prefix));
                    let base = match member.return_type.as_deref().filter(|_| factory).and_then(
                        |return_type_name| sig::type_refs(return_type_name).last().cloned(),
                    ) {
                        Some((short, _))
                            if primitive_keyword(&format!("System.{short}")).is_none() =>
                        {
                            camel(&short)
                        }
                        _ => result_name(&mname),
                    };
                    let base = if base.len() > 24 {
                        "result".to_string()
                    } else {
                        base
                    };
                    let result_variable = builder.unique(&base);
                    builder
                        .lines
                        .push(format!("var {result_variable} = {call};"));
                    self.show(
                        &mut builder,
                        &result_variable,
                        member.return_type.as_deref(),
                    );
                } else {
                    builder.lines.push(format!("{call};"));
                }

                // Show what the call changed: the receiver, or an array it filled.
                if plain_receiver
                    && (member.return_type.is_none() || is_mutator(&mname))
                    && let Some(receiver_name) = recv_name.borrow().as_deref()
                {
                    Self::show_contents(&mut builder, receiver_name, &type_name);
                }

                if is_mutator(&mname) {
                    for (name, csharp_type) in &locals {
                        if csharp_type.ends_with("[]") {
                            Self::show_contents(&mut builder, name, csharp_type);
                        }
                    }
                }
            }
            MemberKind::Property => {
                if member.signature.contains("this[") && args.is_empty() {
                    return None; // indexer whose parameters are missing from the source data
                }

                let receiver_name = receiver(&mut builder);
                let is_indexer =
                    member.signature.contains("this[") || (mname == "Item" && !args.is_empty());
                let access = if is_indexer {
                    format!("{receiver_name}[{joined}]")
                } else {
                    format!("{receiver_name}.{mname}")
                };
                let has_get = member.signature.contains("get;");
                let has_set = member.signature.contains("set;");

                if has_get {
                    let variable = builder.unique(&if is_indexer {
                        "item".to_string()
                    } else {
                        result_name(&mname)
                    });
                    builder.lines.push(format!("var {variable} = {access};"));
                    self.show(&mut builder, &variable, member.return_type.as_deref());
                } else if has_set {
                    let csharp_type =
                        self.to_csharp_type(member.return_type.as_deref()?, &member.signature);
                    let argument = self.value(
                        &csharp_type,
                        member.return_type.as_deref(),
                        &member.name,
                        &mut builder,
                    );
                    let name = builder.unique("newValue");
                    builder.declare(&csharp_type, &name, argument);
                    builder.lines.push(format!("{access} = {name};"));
                } else {
                    return None;
                }
            }
            MemberKind::Field => {
                let receiver_name = receiver(&mut builder);
                let variable = builder.unique(&result_name(&mname));
                builder
                    .lines
                    .push(format!("var {variable} = {receiver_name}.{mname};"));
                let field_type = if self.ecma_type.kind == TypeKind::Enum {
                    None
                } else {
                    member.return_type.as_deref()
                };
                self.show(&mut builder, &variable, field_type);
            }
            MemberKind::Event => {
                let receiver_name = receiver(&mut builder);
                let handler_type = member.return_type.as_deref().map_or_else(
                    || "EventHandler".into(),
                    |handler| self.to_csharp_type(handler, ""),
                );
                let base = generic_args(&handler_type).0;
                let handler = if base.ends_with("EventHandler") {
                    "(sender, e) => { }".to_string()
                } else {
                    self.value(&handler_type, None, "handler", &mut builder)?
                };
                builder
                    .lines
                    .push(format!("{receiver_name}.{mname} += {handler};"));
            }
            MemberKind::Operator => {
                let operator_name = member.name.trim_start_matches("op_");
                let checked = operator_name.starts_with("Checked");
                let operator_name = operator_name.trim_start_matches("Checked");
                let binary_operator = match operator_name {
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
                };
                let unary_operator = match operator_name {
                    "UnaryNegation" => "-",
                    "UnaryPlus" => "+",
                    "LogicalNot" => "!",
                    "OnesComplement" => "~",
                    _ => "",
                };
                let wrap = |expression: String| {
                    if checked {
                        format!("checked({expression})")
                    } else {
                        expression
                    }
                };
                let result_variable = builder.unique("result");

                if !binary_operator.is_empty() && args.len() == 2 {
                    builder.lines.push(format!(
                        "var {result_variable} = {};",
                        wrap(format!("{} {binary_operator} {}", args[0], args[1]))
                    ));
                } else if !unary_operator.is_empty() && args.len() == 1 {
                    builder.lines.push(format!(
                        "var {result_variable} = {};",
                        wrap(format!("{unary_operator}{}", args[0]))
                    ));
                } else if (operator_name == "Implicit" || operator_name == "Explicit")
                    && args.len() == 1
                {
                    let target =
                        self.to_csharp_type(member.return_type.as_deref()?, &member.signature);

                    if operator_name == "Implicit" {
                        builder
                            .lines
                            .push(format!("{target} {result_variable} = {};", args[0]));
                    } else {
                        builder.lines.push(format!(
                            "var {result_variable} = {};",
                            wrap(format!("({target}){}", args[0]))
                        ));
                    }
                } else {
                    return None;
                }
            }
        }

        // Out variables are the other half of every `Try...` result.
        for (name, full) in &outs {
            self.show(&mut builder, name, Some(full));
        }

        if let Some(edge_case) = edge
            && let Some(catch) = &edge_case.catch
        {
            let body = builder.lines.split_off(call_start);

            if body.is_empty() {
                return None;
            }

            let inner = body
                .join("\n")
                .lines()
                .map(|line| format!("    {line}"))
                .collect::<Vec<_>>()
                .join("\n");
            let print = if edge_case.kind == EdgeKind::Null {
                "ex.ParamName"
            } else {
                "ex.Message"
            };
            builder.lines.push(format!(
                "try\n{{\n{inner}\n}}\ncatch ({} ex)\n{{\n    Console.WriteLine({print});\n}}",
                self.to_csharp_type(catch, "")
            ));
        }

        // Separate the setup from the call with a blank line.
        if call_start > 0 && builder.lines.len() > call_start {
            builder.lines.insert(call_start, String::new());
        }

        Some(builder)
    }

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
                .and_then(|r| r.strip_suffix('>'))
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
    fn show_contents(builder: &mut Builder, var: &str, csharp_type: &str) {
        if is_joinable_collection(csharp_type) {
            builder
                .lines
                .push(format!("Console.WriteLine(string.Join(\", \", {var}));"));
        } else if csharp_type == "StringBuilder" {
            builder.lines.push(format!("Console.WriteLine({var});"));
        }
    }

    /// After a constructor: the new object's contents, or one telling property.
    fn show_new(&self, builder: &mut Builder, var: &str) {
        let csharp_type = self.own_csharp_type();

        if is_joinable_collection(&csharp_type) || csharp_type == "StringBuilder" {
            return Self::show_contents(builder, var, &csharp_type);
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
                        .push(format!("Console.WriteLine({var}.{name});"));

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

        let builder = self.member_builder(member, None)?;

        Some(self.done(builder))
    }

    /// The value that triggers an edge case for a parameter of C# type `csharp_type`.
    fn edge_value(kind: EdgeKind, csharp_type: &str) -> Option<String> {
        let int = matches!(csharp_type, "int" | "long" | "short" | "sbyte");
        Some(match kind {
            EdgeKind::Null => format!("({csharp_type})null"),
            EdgeKind::Negative if int => "-1".into(),
            EdgeKind::Missing if csharp_type == "string" => r#""missing""#.into(),
            EdgeKind::Missing if int => "99".into(),
            EdgeKind::BadFormat if csharp_type == "string" => r#""not a number""#.into(),
            EdgeKind::MissingFile if csharp_type == "string" => r#""missing.txt""#.into(),
            EdgeKind::Empty
                if csharp_type.ends_with("[]")
                    || csharp_type.starts_with("IEnumerable<")
                    || csharp_type.starts_with("List<") =>
            {
                "[]".into()
            }
            EdgeKind::NotFound => match generic_args(csharp_type) {
                ("Predicate" | "Func", a)
                    if a.len() == 1 || csharp_type.starts_with("Predicate") =>
                {
                    Self::predicate(&a[0], true)
                }
                _ if csharp_type == "int" => "99".into(),
                _ if csharp_type == "string" => r#""z""#.into(),
                _ => return None,
            },
            _ => return None,
        })
    }

    /// Whether `null` is a sensible argument for a parameter of this type.
    fn ref_like(&self, csharp_type: &str, full: &str) -> bool {
        if csharp_type == "string" || csharp_type == "object" || csharp_type.ends_with("[]") {
            return true;
        }

        let (base, args) = generic_args(csharp_type);

        if !args.is_empty() {
            return matches!(
                base,
                "IEnumerable"
                    | "IList"
                    | "ICollection"
                    | "List"
                    | "Dictionary"
                    | "IDictionary"
                    | "Func"
                    | "Action"
                    | "Predicate"
                    | "Comparison"
                    | "IComparer"
                    | "IEqualityComparer"
            );
        }

        matches!(
            self.kind_of(full),
            Some(TypeKind::Class | TypeKind::Delegate | TypeKind::Interface)
        )
    }

    /// Edge cases the documentation itself promises: each exception the member lists, plus the
    /// failing branch of `Try...` methods and the "nothing found" result of searches.
    fn edge_plans(&self, member: &EcmaMember) -> Vec<Edge> {
        let cs_of = |name: &str| -> Option<(String, &String)> {
            let parameter_index = member.param_names.iter().position(|n| n == name)?;
            Some((
                self.to_csharp_type(&member.param_types[parameter_index], &member.signature),
                &member.param_types[parameter_index],
            ))
        };
        let mods = param_modifiers(&member.signature, member.param_types.len());
        let mut output: Vec<Edge> = Vec::new();
        let mut push = |kind, param: Option<&str>, catch: Option<&str>, caption: String| {
            if !output.iter().any(|existing| {
                existing.catch == catch.map(str::to_string) && existing.kind == kind
            }) {
                output.push(Edge {
                    kind,
                    param: param.map(str::to_string),
                    catch: catch.map(str::to_string),
                    caption,
                });
            }
        };

        for (exception_type, refs, text) in doc_exceptions(&member.docs) {
            let short = exception_type
                .rsplit('.')
                .next()
                .unwrap_or(&exception_type)
                .to_string();
            let param = refs
                .iter()
                .find(|reference| member.param_names.contains(reference))
                .cloned();
            let when = |what: &str, parameter_name: &str| {
                format!(
                    "When <code>{parameter_name}</code> {what}, <code>{short}</code> is thrown:"
                )
            };

            match (exception_type.as_str(), param) {
                ("System.ArgumentNullException", Some(parameter_name)) => {
                    if let Some((csharp_type, full)) = cs_of(&parameter_name)
                        && self.ref_like(&csharp_type, full)
                    {
                        let c = when("is <code>null</code>", &parameter_name);
                        push(
                            EdgeKind::Null,
                            Some(&parameter_name),
                            Some(&exception_type),
                            c,
                        );
                    }
                }
                ("System.ArgumentOutOfRangeException", Some(parameter_name)) => {
                    if let Some((csharp_type, _)) = cs_of(&parameter_name)
                        && matches!(csharp_type.as_str(), "int" | "long" | "short")
                    {
                        let c = when("is negative", &parameter_name);
                        push(
                            EdgeKind::Negative,
                            Some(&parameter_name),
                            Some(&exception_type),
                            c,
                        );
                    }
                }
                ("System.Collections.Generic.KeyNotFoundException", Some(parameter_name)) => {
                    let c = when("is not in the collection", &parameter_name);
                    push(
                        EdgeKind::Missing,
                        Some(&parameter_name),
                        Some(&exception_type),
                        c,
                    );
                }
                ("System.FormatException", Some(parameter_name))
                    if member.name.starts_with("Parse") =>
                {
                    let c = when("is not valid text", &parameter_name);
                    push(
                        EdgeKind::BadFormat,
                        Some(&parameter_name),
                        Some(&exception_type),
                        c,
                    );
                }
                (
                    "System.IO.FileNotFoundException" | "System.IO.DirectoryNotFoundException",
                    Some(parameter_name),
                ) if exception_type.ends_with("FileNotFoundException") => {
                    let c = when("names a file that does not exist", &parameter_name);
                    push(
                        EdgeKind::MissingFile,
                        Some(&parameter_name),
                        Some(&exception_type),
                        c,
                    );
                }
                ("System.InvalidOperationException", _) if text.contains("empty") => {
                    let recv = self.own_csharp_type();
                    let c = "On an empty collection, <code>System.InvalidOperationException</code> is thrown:"
                        .to_string();

                    if mods.first() == Some(&"this") {
                        let first = member.param_names[0].clone();
                        push(EdgeKind::Empty, Some(&first), Some(&exception_type), c);
                    } else if is_joinable_collection(&recv) && !member.signature.contains("static ")
                    {
                        push(EdgeKind::Empty, None, Some(&exception_type), c);
                    }
                }
                _ => {}
            }
        }

        let base = base_name(&member.name);

        if base.starts_with("Try") && mods.contains(&"out") {
            let key = member.param_names.iter().zip(&member.param_types).find(
                |(parameter_name, parameter_type)| {
                    let parameter_name = parameter_name.to_lowercase();
                    (parameter_type.ends_with("String") || parameter_type.ends_with("Int32"))
                        && !["provider", "style", "format", "culture"]
                            .iter()
                            .any(|hint| parameter_name.contains(hint))
                },
            );

            if let Some((parameter_name, parameter_type)) = key {
                let kind = if base.starts_with("TryParse") && parameter_type.ends_with("String") {
                    EdgeKind::BadFormat
                } else {
                    EdgeKind::Missing
                };
                push(
                    kind,
                    Some(parameter_name),
                    None,
                    "When it fails, it returns <code>false</code> and the out value is the default:"
                        .into(),
                );
            }
        }
        const SEARCH: [&str; 8] = [
            "IndexOf",
            "LastIndexOf",
            "Contains",
            "ContainsKey",
            "Remove",
            "Find",
            "FindIndex",
            "Exists",
        ];

        if SEARCH.contains(&base)
            && !member.signature.contains("static ")
            && is_joinable_collection(&self.own_csharp_type())
        {
            let target = member
                .param_names
                .iter()
                .zip(&member.param_types)
                .find(|(_, t)| {
                    let csharp_type = self.to_csharp_type(t, &member.signature);
                    Self::edge_value(EdgeKind::NotFound, &csharp_type).is_some()
                });

            if let Some((n, _)) = target {
                push(
                    EdgeKind::NotFound,
                    Some(n),
                    None,
                    "When nothing matches, the not-found result comes back:".into(),
                );
            }
        }

        output.truncate(2);

        output
    }

    /// Edge-case examples for a member: (caption, code).
    pub fn member_edge_examples(&self, member: &EcmaMember) -> Vec<(String, String)> {
        let mut output = Vec::new();

        if self.attribute_short_name().is_some() {
            // Bad attribute arguments fail at compile time, not with an exception you can catch.
            return output;
        }

        for edge_case in self.edge_plans(member) {
            self.used_namespaces.borrow_mut().clear();
            self.seed
                .set(!(edge_case.kind == EdgeKind::Empty && edge_case.param.is_none()));
            let builder = self.member_builder(member, Some(&edge_case));
            self.seed.set(true);

            if let Some(builder) = builder {
                output.push((edge_case.caption.clone(), self.done(builder)));
            }
        }

        output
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
        let short = name.strip_suffix("Attribute").filter(|s| !s.is_empty())?;
        // `XAttribute` is an XML node, not an attribute, so follow the base types up to
        // `System.Attribute`. A base type outside the model is judged by its name.
        let mut base = self.ecma_type.base.clone();
        let derives = loop {
            match base.as_deref() {
                Some("System.Attribute") => break true,
                Some(builder) => match self.model.by_docid.get(builder) {
                    Some(&type_index) => base = self.model.types[type_index].base.clone(),
                    None => break builder.ends_with("Attribute"),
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
        let short = short.as_str();
        let mut builder = Builder::default();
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
        let args = ctors
            .into_iter()
            .filter_map(|member| {
                member
                    .param_types
                    .iter()
                    .zip(&member.param_names)
                    .map(|(full, pname)| {
                        let csharp_type = self.to_csharp_type(full, &member.signature);
                        let known: String = match (short, pname.as_str()) {
                            (s, "message") if s.starts_with("Obsolete") => {
                                "\"Use the new API instead.\"".into()
                            }
                            ("RequiresUnreferencedCode" | "RequiresDynamicCode", "message") => {
                                "\"Uses reflection to read properties.\"".into()
                            }
                            ("RequiresAssemblyFiles", "message") => {
                                "\"Reads Assembly.Location.\"".into()
                            }
                            ("RequiresPreviewFeatures", "message") => {
                                "\"This API is in preview.\"".into()
                            }
                            ("UnsupportedOSPlatform", "message") => {
                                "\"Not available on this platform.\"".into()
                            }
                            ("LibraryImport", "libraryName") | ("DllImport", "dllName") => {
                                "\"libc\"".into()
                            }
                            ("JsonSerializable", "type") => "typeof(Person)".into(),
                            ("JsonConverter", "converterType") => {
                                "typeof(JsonStringEnumConverter)".into()
                            }
                            ("GeneratedRegex", "matchTimeoutMilliseconds") => "1000".into(),
                            ("Conditional", "conditionString") => "\"DEBUG\"".into(),
                            ("DebuggerDisplay", "value") => "\"{Name}\"".into(),
                            ("InternalsVisibleTo", "assemblyName") => "\"MyApp.Tests\"".into(),
                            ("AttributeUsage", "validOn") => "AttributeTargets.Class".into(),
                            ("CallerArgumentExpression", "parameterName") => "\"condition\"".into(),
                            ("MethodImpl", "methodImplOptions") => {
                                "MethodImplOptions.AggressiveInlining".into()
                            }
                            ("JsonDerivedType", "derivedType") => "typeof(Dog)".into(),
                            ("JsonDerivedType", "typeDiscriminator") => "\"dog\"".into(),
                            ("MemberNotNull", "member") => "nameof(Name)".into(),
                            ("StringSyntax", "syntax") => "StringSyntaxAttribute.Regex".into(),
                            ("JSImport", "functionName") => "\"globalThis.console.log\"".into(),
                            ("Experimental", "diagnosticId") => "\"MYLIB001\"".into(),
                            (_, "category") if short.contains("SuppressMessage") => {
                                "\"Trimming\"".into()
                            }
                            (_, "checkId") if short.contains("SuppressMessage") => {
                                "\"IL2026:RequiresUnreferencedCode\"".into()
                            }
                            _ => String::new(),
                        };

                        if !known.is_empty() {
                            // Picked by hand, so it is already a valid attribute argument.
                            return Some(known);
                        }

                        let v = self.value(&csharp_type, Some(full), pname, &mut builder)?;
                        let constant = v.starts_with(['"', '\'', '-', '@'])
                            || v.starts_with(|c: char| c.is_ascii_digit())
                            || v == "true"
                            || v == "false"
                            || v.starts_with("typeof(")
                            || self.kind_of(full) == Some(TypeKind::Enum);

                        constant.then_some(v)
                    })
                    .collect::<Option<Vec<_>>>()
            })
            // Prefer one argument (`[Obsolete("...")]`), then none (`[Required]`), then more.
            .min_by_key(|a| (a.len() != 1, a.len()))?;
        let attr = if args.is_empty() {
            format!("[{short}]")
        } else {
            format!("[{short}({})]", args.join(", "))
        };
        let code = match short {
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
                    "var json = JsonSerializer.Serialize(new Person(\"Alice\"), AppJsonContext.Default.Person);\nConsole.WriteLine(json);\n\nrecord Person(string Name);\n\n{attr}\npartial class AppJsonContext : JsonSerializerContext\n{{\n}}"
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
                let ty = if short == "NotNullWhen" {
                    "string?"
                } else {
                    "string"
                };
                format!(
                    "if (TryFind(\"Alice\", out var name))\n{{\n    Console.WriteLine(name.Length);\n}}\n\nstatic bool TryFind(string key, {attr} out {ty} value)\n{{\n    value = key == \"Alice\" ? \"Alice Smith\" : null;\n    return value != null;\n}}"
                )
            }
            "MemberNotNull" => format!(
                "class Person\n{{\n    public string? Name {{ get; private set; }}\n\n    {attr}\n    public void Load() => Name = \"Alice\";\n}}"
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
            _ => self.attribute_on_target(&attr)?,
        };
        builder.lines.push(code);

        Some(self.done(builder))
    }

    /// `attr` on the first target its `[AttributeUsage]` allows (none declared means all).
    fn attribute_on_target(&self, attr: &str) -> Option<String> {
        let usage = self
            .ecma_type
            .attribute_usage
            .as_deref()
            .unwrap_or("AttributeTargets.All");
        let allows = |t: &str| {
            usage.contains("AttributeTargets.All")
                || usage.contains(&format!("AttributeTargets.{t}"))
        };
        Some(if allows("Property") {
            format!("class Person\n{{\n    {attr}\n    public string Name {{ get; set; }}\n}}")
        } else if allows("Method") {
            format!(
                "class OrderService\n{{\n    {attr}\n    public void PlaceOrder()\n    {{\n    }}\n}}"
            )
        } else if allows("Class") {
            format!("{attr}\nclass Person\n{{\n    public string Name {{ get; set; }}\n}}")
        } else if allows("Constructor") {
            format!("class Person\n{{\n    {attr}\n    public Person()\n    {{\n    }}\n}}")
        } else if allows("Field") {
            format!("class Counter\n{{\n    {attr}\n    private int count;\n}}")
        } else if allows("Parameter") {
            format!(
                "class Greeter\n{{\n    public void Greet({attr} string name)\n    {{\n    }}\n}}"
            )
        } else if allows("Enum") {
            format!("{attr}\nenum Color\n{{\n    Red,\n    Green,\n    Blue,\n}}")
        } else if allows("Struct") {
            format!("{attr}\nstruct Point\n{{\n    public int X;\n    public int Y;\n}}")
        } else if allows("Interface") {
            format!("{attr}\ninterface IShape\n{{\n    double Area();\n}}")
        } else if allows("Delegate") {
            format!("{attr}\ndelegate int Callback(int value);")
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
        let simple = self.simple();

        match self.ecma_type.kind {
            TypeKind::Enum => {
                let first =
                    self.ecma_type.members.iter().find(|member| {
                        member.kind == MemberKind::Field && member.name != "value__"
                    })?;
                let mut builder = Builder::default();
                let variable = camel(&self.simple());
                builder
                    .lines
                    .push(format!("var {variable} = {type_name}.{};", first.name));
                builder
                    .lines
                    .push(format!("Console.WriteLine({variable});"));

                Some(self.done(builder))
            }
            TypeKind::Delegate => {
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
                    let (pname, parameter_type_name) =
                        (words.last()?, words[..words.len() - 1].join(" "));
                    let csharp_type = self.to_csharp_type(&parameter_type_name, sig_text);
                    let name = builder.unique(&safe_name(pname));
                    let argument_value = self.value(&csharp_type, None, pname, &mut builder);
                    builder.declare(&csharp_type, &name, argument_value);
                    args.push(name);
                }

                if has_by_reference_parameter(&pieces) {
                    return Some(self.done(builder));
                }

                let call = format!("handler({})", args.join(", "));

                if ret_cs == "void" {
                    builder.lines.push(format!("{call};"));
                } else {
                    builder.lines.push(format!("var result = {call};"));
                }

                Some(self.done(builder))
            }
            _ => {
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
                        "\"Something went wrong.\""
                    } else {
                        ""
                    };

                    if msg_ctor || self.has_default_ctor() {
                        let mut builder = Builder::default();
                        builder.lines.push(format!(
                            "try\n{{\n    throw new {type_name}({argument});\n}}\ncatch ({type_name} e)\n{{\n    Console.WriteLine(e.Message);\n}}"
                        ));

                        return Some(self.done(builder));
                    }
                }

                if !is_static_class
                    && !self.ecma_type.signature.contains("abstract ")
                    && self.ecma_type.kind != TypeKind::Interface
                    && let Some(ctor) = self.simplest(MemberKind::Constructor, None)
                    && let Some(mut builder) = self.member_builder(ctor, None)
                {
                    let variable = camel(&simple);

                    if let Some(property) =
                        self.simplest(MemberKind::Property, Some(true))
                            .filter(|property| {
                                !property.signature.contains("this[")
                                    && property.signature.contains("get;")
                            })
                        && builder.names.contains(&variable)
                        && builder.params.is_empty()
                    {
                        builder
                            .lines
                            .push(format!("Console.WriteLine({variable}.{});", property.name));
                    }

                    return Some(self.done(builder));
                }

                // Static classes, interfaces and abstract types: show the simplest method, or else a property.
                let member = self
                    .simplest(MemberKind::Method, None)
                    .and_then(|member| {
                        self.member_builder(member, None)
                            .map(|builder| (member, builder))
                    })
                    .or_else(|| {
                        self.simplest(MemberKind::Property, None)
                            .and_then(|member| {
                                self.member_builder(member, None)
                                    .map(|builder| (member, builder))
                            })
                    });

                member.map(|(_, builder)| self.done(builder))
            }
        }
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
        .trim_start_matches(|c: char| c.is_ascii_alphabetic())
        .trim_start_matches(')');

    digits.chars().next().is_some_and(|c| c.is_ascii_digit())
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
fn result_name(member: &str) -> String {
    if member == "ToString" {
        return "text".into();
    }

    let mut remaining = member;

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
    pieces
        .iter()
        .any(|p| p.split_whitespace().any(|w| w == "out" || w == "ref"))
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum EdgeKind {
    Null,
    Negative,
    Missing,
    BadFormat,
    MissingFile,
    Empty,
    NotFound,
}

/// One edge case of a member: which parameter gets the unusual value and what is caught.
struct Edge {
    kind: EdgeKind,
    param: Option<String>,
    /// Full name of the documented exception; `None` when the case just returns a result.
    catch: Option<String>,
    /// HTML sentence shown above the code.
    caption: String,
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

/// `<exception cref="T:…">…</exception>` entries of a member's docs: (type, `paramref` names, lowercase text).
fn doc_exceptions(docs: &str) -> Vec<(String, Vec<String>, String)> {
    let mut output = Vec::new();
    let mut rest = docs;

    while let Some(start) = rest.find("<exception ") {
        rest = &rest[start + 11..];
        let end = rest.find("</exception>").unwrap_or(rest.len());
        let (segment, after) = rest.split_at(end);
        rest = after;

        let Some(cref_start) = segment.find("cref=\"") else {
            continue;
        };
        let exception_type = segment[cref_start + 6..].split('"').next().unwrap_or("");
        let exception_type = exception_type
            .strip_prefix("T:")
            .unwrap_or(exception_type)
            .to_string();
        let mut refs = Vec::new();
        let mut cursor = segment;

        while let Some(name_start) = cursor.find("<paramref name=\"") {
            cursor = &cursor[name_start + 16..];

            if let Some(name) = cursor.split('"').next() {
                refs.push(name.to_string());
            }
        }

        output.push((exception_type, refs, segment.to_lowercase()));
    }

    output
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
    fn reads_exceptions_and_their_parameters_from_docs() {
        let docs = r#"<Docs><exception cref="T:System.ArgumentNullException"><paramref name="match" /> is <see langword="null" />.</exception><exception cref="T:System.InvalidOperationException">The stack is empty.</exception></Docs>"#;
        let ex = doc_exceptions(docs);
        assert_eq!(ex.len(), 2);
        assert_eq!(ex[0].0, "System.ArgumentNullException");
        assert_eq!(ex[0].1, vec!["match"]);
        assert!(ex[1].2.contains("empty"));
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
            "using System.Text.Json.Serialization;\n\nclass Person\n{\n    [JsonPropertyName(\"name\")]\n    public string Name { get; set; }\n}"
        );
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
        let g = ExampleGenerator::new(&model, &ecma_type);
        let code = g.type_example().unwrap();
        assert!(
            code.contains(
                "[GeneratedRegex(@\"\\d+\")]\n    internal static partial Regex Digits { get; }"
            ),
            "{code}"
        );
        // The constructor is shown applied, never with `new`.
        assert_eq!(g.member_example(&ecma_type.members[0]).unwrap(), code);
        assert!(g.member_edge_examples(&ecma_type.members[0]).is_empty());
    }
}

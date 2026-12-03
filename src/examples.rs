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
    /// Declare `name` of type `cs`, as a local with `value`, or as a method parameter.
    fn declare(&mut self, cs: &str, name: &str, value: Option<String>) {
        self.names.insert(name.to_string());
        match value {
            Some(v) => self.lines.push(format!("{cs} {name} = {v};")),
            None => self.params.push((cs.to_string(), name.to_string())),
        }
    }

    fn unique(&self, base: &str) -> String {
        if !self.names.contains(base) {
            return base.to_string();
        }
        (2..)
            .map(|i| format!("{base}{i}"))
            .find(|n| !self.names.contains(n))
            .unwrap()
    }

    fn finish(self, extra: BTreeSet<String>) -> String {
        let mut out = String::new();
        let mut usings: BTreeSet<String> = self.usings.iter().map(|s| s.to_string()).collect();
        usings.extend(extra.into_iter().filter(|u| u != "System" && !u.is_empty()));
        for u in &usings {
            out.push_str(&format!("using {u};\n"));
        }
        if !usings.is_empty() {
            out.push('\n');
        }
        if self.params.is_empty() && self.generic.is_none() {
            out.push_str(&self.lines.join("\n"));
        } else {
            let ps: Vec<String> = self
                .params
                .iter()
                .map(|(t, n)| format!("{t} {n}"))
                .collect();
            let is_async = self.lines.iter().any(|l| l.contains("await "));
            let ret = if is_async { "async Task" } else { "void" };
            let (tps, where_clauses) = match &self.generic {
                Some((tp, w)) => (format!("<{tp}>"), format!("\n    {w}")),
                None => (String::new(), String::new()),
            };
            out.push_str(&format!(
                "{ret} Example{tps}({}){where_clauses}\n{{\n",
                ps.join(", ")
            ));
            for l in &self.lines {
                if l.is_empty() {
                    out.push('\n');
                }
                for sub in l.lines() {
                    out.push_str("    ");
                    out.push_str(sub);
                    out.push('\n');
                }
            }
            out.push('}');
        }
        out
    }
}

pub struct Gen<'a> {
    model: &'a Model,
    et: &'a EcmaType,
    /// Namespaces referenced by the example being generated; they become using directives.
    used_ns: RefCell<BTreeSet<String>>,
    /// Generic parameters kept as type parameters (not substituted), for static abstract members.
    kept: RefCell<BTreeSet<String>>,
    /// Whether instance receivers start with data (off for the empty-collection edge case).
    seed: Cell<bool>,
}

fn is_generic_param(id: &str) -> bool {
    let mut c = id.chars();
    c.next() == Some('T')
        && c.next()
            .is_none_or(|x| x.is_ascii_uppercase() || x.is_ascii_digit())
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
    let s = if simple.len() > 1
        && simple.starts_with('I')
        && simple[1..2].chars().all(|c| c.is_ascii_uppercase())
    {
        &simple[1..]
    } else {
        simple
    };
    let mut chars = s.chars();
    let name = match chars.next() {
        Some(f) => f.to_lowercase().collect::<String>() + chars.as_str(),
        None => "value".to_string(),
    };
    if KEYWORDS.binary_search(&name.as_str()).is_ok() {
        format!("{name}Value")
    } else {
        name
    }
}

/// Split a parameter list at top-level commas.
fn split_top(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut depth = 0;
    let mut cur = String::new();
    for c in s.chars() {
        match c {
            '<' | '(' | '[' => depth += 1,
            '>' | ')' | ']' => depth -= 1,
            ',' if depth == 0 => {
                out.push(cur.trim().to_string());
                cur.clear();
                continue;
            }
            _ => {}
        }
        cur.push(c);
    }
    if !cur.trim().is_empty() {
        out.push(cur.trim().to_string());
    }
    out
}

/// The parameter list text of a signature: `(…)`, or `[…]` for indexers.
fn param_list(sig: &str) -> Option<&str> {
    let (open, close) = if sig.contains("this[") {
        ('[', ']')
    } else {
        ('(', ')')
    };
    let start = if open == '[' {
        sig.find("this[")? + 4
    } else {
        sig.find(open)?
    };
    let mut depth = 0;
    for (i, c) in sig[start..].char_indices() {
        if c == open {
            depth += 1;
        } else if c == close {
            depth -= 1;
            if depth == 0 {
                return Some(&sig[start + 1..start + i]);
            }
        }
    }
    None
}

/// Modifiers per parameter: `out`, `ref`, `in`, `this`, `params` or "".
fn param_modifiers(sig: &str, n: usize) -> Vec<&'static str> {
    let pieces = param_list(sig).map(split_top).unwrap_or_default();
    (0..n)
        .map(|i| {
            let Some(p) = pieces.get(i) else { return "" };
            let mut p = p.as_str();
            while p.starts_with('[') {
                p = p.find(']').map(|j| p[j + 1..].trim_start()).unwrap_or(p);
            }
            let words: Vec<&str> = p.split_whitespace().take(3).collect();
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
fn generic_args(cs: &str) -> (&str, Vec<String>) {
    match (cs.find('<'), cs.rfind('>')) {
        (Some(a), Some(b)) if b > a && b == cs.len() - 1 => (&cs[..a], split_top(&cs[a + 1..b])),
        _ => (cs, Vec::new()),
    }
}

const LAMBDA_NAMES: [&str; 6] = ["x", "y", "z", "w", "v", "u"];

fn lambda_params(n: usize) -> String {
    match n {
        0 => "()".into(),
        1 => "x".into(),
        _ => format!(
            "({})",
            LAMBDA_NAMES
                .iter()
                .take(n)
                .cloned()
                .collect::<Vec<_>>()
                .join(", ")
        ),
    }
}

impl<'a> Gen<'a> {
    pub fn new(model: &'a Model, et: &'a EcmaType) -> Self {
        Gen {
            model,
            et,
            used_ns: RefCell::new(BTreeSet::new()),
            kept: RefCell::new(BTreeSet::new()),
            seed: Cell::new(true),
        }
    }

    /// Render the builder, adding using directives for the type's own namespace
    /// and every namespace referenced while generating.
    fn done(&self, b: Builder) -> String {
        let mut ns = std::mem::take(&mut *self.used_ns.borrow_mut());
        ns.insert(self.et.namespace.clone());
        // Only real namespaces: a nested type written `System.Environment.SpecialFolder`
        // would otherwise produce `using System.Environment;`.
        ns.retain(|n| self.model.namespaces.contains_key(n));
        b.finish(ns)
    }

    fn subst(&self, generic: &str, extra_sig: &str) -> String {
        if self.kept.borrow().contains(generic) {
            return generic.to_string();
        }
        let class_constrained = |s: &str| s.contains(&format!("where {generic} : class"));
        if class_constrained(&self.et.signature)
            || class_constrained(extra_sig)
            || generic == "TKey"
        {
            "string".into()
        } else {
            "int".into()
        }
    }

    /// Type parameters of the current type: `IAdditionOperators<TSelf,TOther,TResult>` -> [TSelf, TOther, TResult].
    fn own_type_params(&self) -> Vec<String> {
        let name = &self.et.name;
        match (name.find('<'), name.rfind('>')) {
            (Some(a), Some(b)) if b > a => split_top(&name[a + 1..b])
                .into_iter()
                .map(|p| {
                    p.trim_start_matches("in ")
                        .trim_start_matches("out ")
                        .trim()
                        .to_string()
                })
                .collect(),
            _ => Vec::new(),
        }
    }

    /// Where clauses for a generic wrapper that calls a static abstract member of this interface.
    fn static_iface_where(&self, first: &str) -> String {
        let iface = self.type_cs();
        let own = self
            .et
            .signature
            .find(" where ")
            .map(|i| self.et.signature[i + 1..].trim().to_string())
            .unwrap_or_default();
        let mut clauses: Vec<String> = if own.is_empty() {
            Vec::new()
        } else {
            own.split(" where ")
                .map(|c| c.trim_start_matches("where ").trim().to_string())
                .collect()
        };
        match clauses
            .iter_mut()
            .find(|c| c.starts_with(&format!("{first} :")))
        {
            Some(c) => {
                if !c.split([',', ':']).any(|p| p.trim() == iface) {
                    c.push_str(&format!(", {iface}"));
                }
            }
            None => clauses.insert(0, format!("{first} : {iface}")),
        }
        clauses
            .iter()
            .map(|c| format!("where {c}"))
            .collect::<Vec<_>>()
            .join(" ")
    }

    /// Full ECMA type name (or short C#) -> C# source type with generics substituted.
    fn cs_type(&self, full: &str, sig_ctx: &str) -> String {
        let mut out = String::new();
        let chars: Vec<char> = full.chars().collect();
        let mut i = 0;
        while i < chars.len() {
            let c = chars[i];
            if c.is_alphabetic() || c == '_' {
                let start = i;
                while i < chars.len()
                    && (chars[i].is_alphanumeric() || matches!(chars[i], '_' | '.' | '`'))
                {
                    i += 1;
                }
                let id: String = chars[start..i].iter().collect();
                let id = id.split('`').next().unwrap_or(&id).to_string();
                if let Some(k) = primitive_keyword(&id) {
                    out.push_str(k);
                } else if is_generic_param(&id) {
                    out.push_str(&self.subst(&id, sig_ctx));
                } else {
                    if let Some((ns, _)) = id.rsplit_once('.') {
                        self.used_ns.borrow_mut().insert(ns.to_string());
                    }
                    out.push_str(id.rsplit('.').next().unwrap_or(&id));
                }
                continue;
            }
            match c {
                '+' => out.push('.'),
                '&' => {}
                ',' => {
                    out.push_str(", ");
                    while i + 1 < chars.len() && chars[i + 1] == ' ' {
                        i += 1;
                    }
                }
                _ => out.push(c),
            }
            i += 1;
        }
        out
    }

    /// For types with `Parse`: a string that parses, and a format that round-trips it.
    fn parse_sample(&self) -> Option<(&'static str, &'static str)> {
        Some(match self.et.docid.strip_prefix("System.")? {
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
        let t = &self.model.types[*self.model.by_docid.get(&docid)?];
        if t.kind != TypeKind::Enum {
            return None;
        }
        let name = self.cs_type(&t.name, "");
        let picked = match name.as_str() {
            "BindingFlags" => return Some("BindingFlags.Public | BindingFlags.Instance".into()),
            "NumberStyles" => "Any",
            "FileMode" => "OpenOrCreate",
            "RegexOptions" => "IgnoreCase",
            _ => "None",
        };
        let fields = || {
            t.members
                .iter()
                .filter(|m| m.kind == MemberKind::Field && m.name != "value__")
        };
        // Flags-style enums read best with no flags set; otherwise the first member.
        let f = fields()
            .find(|m| m.name == picked)
            .or_else(|| fields().next())?;
        Some(format!("{name}.{}", f.name))
    }

    /// `Activity+Enumerator<T>` -> `Enumerator`
    fn simple(&self) -> String {
        model::simple_name(&self.et.name.replace('+', ".")).to_string()
    }

    fn kind_of(&self, full: &str) -> Option<TypeKind> {
        let docid = sig::type_refs(full).last()?.1.clone();
        self.model
            .by_docid
            .get(&docid)
            .map(|i| self.model.types[*i].kind)
    }

    /// A sensible value for a type, or None when the caller should receive it as a parameter.
    fn value(&self, cs: &str, full: Option<&str>, name: &str, b: &mut Builder) -> Option<String> {
        let lname = name.to_lowercase();
        let cs = cs.trim();
        if let Some(inner) = cs.strip_suffix('?') {
            return self.value(inner, None, name, b);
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
        let lit = match cs {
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
                b.usings.insert("System.Threading");
                "CancellationToken.None".into()
            }
            "Encoding" => {
                b.usings.insert("System.Text");
                "Encoding.UTF8".into()
            }
            "StringBuilder" => {
                b.usings.insert("System.Text");
                "new StringBuilder(\"text\")".into()
            }
            "CultureInfo" | "IFormatProvider" => {
                b.usings.insert("System.Globalization");
                "CultureInfo.InvariantCulture".into()
            }
            "Stream" | "MemoryStream" => {
                b.usings.insert("System.IO");
                "new MemoryStream()".into()
            }
            "TextReader" | "StringReader" => {
                b.usings.insert("System.IO");
                "new StringReader(\"text\")".into()
            }
            "TextWriter" | "StringWriter" => {
                b.usings.insert("System.IO");
                "new StringWriter()".into()
            }
            _ => String::new(),
        };
        if !lit.is_empty() {
            return Some(lit);
        }
        // arrays
        if let Some(elem) = cs.strip_suffix("[]") {
            if elem.contains('[') {
                return None;
            }
            return self.collection(elem, name, b);
        }
        if cs.contains("[,") {
            return None;
        }
        let (base, args) = generic_args(cs);
        match (base, args.len()) {
            ("Vector64" | "Vector128" | "Vector256" | "Vector512" | "Vector", 1) => {
                let v = self.value(&args[0], None, name, b)?;
                return Some(if base == "Vector" {
                    format!("new Vector<{}>({v})", args[0])
                } else {
                    format!("{base}.Create<{}>({v})", args[0])
                });
            }
            ("ReadOnlySpan", 1) if args[0] == "byte" && lname.starts_with("utf8") => {
                return Some(format!("{}u8", self.value("string", None, name, b)?));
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
                    return self.value("string", None, name, b);
                }
                return self.collection(&args[0], name, b);
            }
            ("Memory" | "ReadOnlyMemory" | "ArraySegment", 1) => {
                let c = self.collection(&args[0], name, b)?;
                return Some(format!(
                    "new {}[] {{ {} }}",
                    args[0],
                    c.trim_start_matches('[').trim_end_matches(']')
                ));
            }
            ("Dictionary" | "IDictionary" | "IReadOnlyDictionary", 2) => {
                let k = self.value(&args[0], None, "key", b)?;
                let v = self.value(&args[1], None, "value", b)?;
                return Some(format!(
                    "new Dictionary<{}, {}> {{ [{k}] = {v} }}",
                    args[0], args[1]
                ));
            }
            ("KeyValuePair", 2) => {
                let k = self.value(&args[0], None, "key", b)?;
                let v = self.value(&args[1], None, "value", b)?;
                return Some(format!(
                    "new KeyValuePair<{}, {}>({k}, {v})",
                    args[0], args[1]
                ));
            }
            ("Task" | "ValueTask", 1) => {
                let v = self.value(&args[0], None, name, b)?;
                return Some(if base == "Task" {
                    format!("Task.FromResult({v})")
                } else {
                    format!("ValueTask.FromResult({v})")
                });
            }
            ("Nullable", 1) => return self.value(&args[0], None, name, b),
            ("IComparer" | "Comparer", 1) => return Some(format!("Comparer<{}>.Default", args[0])),
            ("IEqualityComparer" | "EqualityComparer", 1) => {
                return Some(format!("EqualityComparer<{}>.Default", args[0]));
            }
            ("Func", n) if n >= 1 => {
                if let Some(l) = Self::func_lambda(&args[..n - 1], &args[n - 1]) {
                    return Some(l);
                }
                let ret = self.value(&args[n - 1], None, "result", b)?;
                return Some(format!("{} => {ret}", lambda_params(n - 1)));
            }
            ("Action", n) => return Some(format!("{} => {{ }}", lambda_params(n))),
            ("Predicate", 1) => return Some(Self::predicate(&args[0], false)),
            ("Comparison", 1) => {
                return Some(match args[0].as_str() {
                    "int" | "string" => "(x, y) => y.CompareTo(x)".into(),
                    _ => "(x, y) => 0".into(),
                });
            }
            ("Converter", 2) => {
                if let Some(l) = Self::func_lambda(&args[..1], &args[1]) {
                    return Some(l);
                }
                let ret = self.value(&args[1], None, "result", b)?;
                return Some(format!("x => {ret}"));
            }
            ("EventHandler", 1) => return Some("(sender, e) => { }".into()),
            _ => {}
        }
        if let Some(full) = full {
            if let Some(v) = self.enum_first_value(full) {
                return Some(v);
            }
            if self.kind_of(full) == Some(TypeKind::Struct) && !cs.contains("Span") {
                return Some("default".into());
            }
        }
        None
    }

    fn collection(&self, elem: &str, name: &str, b: &mut Builder) -> Option<String> {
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
        let one = self.value(elem, None, name, b)?;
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

    fn type_cs(&self) -> String {
        self.cs_type(&self.et.name, "")
    }

    fn has_default_ctor(&self) -> bool {
        let s = &self.et.signature;
        if s.contains("abstract ") || s.contains("static ") || self.et.kind == TypeKind::Interface {
            return false;
        }
        self.et.kind == TypeKind::Struct
            || self.et.members.iter().any(|m| {
                m.kind == MemberKind::Constructor
                    && m.param_types.is_empty()
                    && m.signature.starts_with("public")
            })
    }

    /// Declare a receiver variable for instance members.
    fn receiver(&self, b: &mut Builder) -> String {
        let t = self.type_cs();
        // Primitives start from a literal: `int number = 42;`, not `new Int32()`.
        if let Some(kw) =
            primitive_keyword(&self.et.docid).filter(|k| *k != "object" && *k != "void")
        {
            let lit = match kw {
                "string" => "\"Hello\"".to_string(),
                "bool" => "true".into(),
                "char" => "'a'".into(),
                "double" => "3.5".into(),
                "float" => "3.5f".into(),
                "decimal" => "3.5m".into(),
                _ => typed_literal(kw, "42"),
            };
            let name = b.unique(if kw == "string" {
                "text"
            } else if kw == "bool" {
                "flag"
            } else if kw == "char" {
                "letter"
            } else {
                "number"
            });
            b.declare(kw, &name, Some(lit));
            return name;
        }
        let name = b.unique(&camel(&self.simple()));
        if let Some(init) = self.seeded_new(&t, b) {
            b.declare("var", &name, Some(init));
        } else if self.has_default_ctor() {
            b.declare("var", &name, Some(format!("new {t}()")));
        } else {
            b.declare(&t, &name, None);
        }
        name
    }

    /// A receiver that already holds data, so `Find`, `IndexOf`, `CopyTo`, `Pop`... have something
    /// to work on: `new List<int>([1, 2, 3])`, `new Dictionary<string, int> { { "a", 1 }, ... }`.
    fn seeded_new(&self, t: &str, b: &mut Builder) -> Option<String> {
        if !self.seed.get()
            || self.et.signature.contains("abstract ")
            || self.et.signature.contains("static ")
            || !matches!(self.et.kind, TypeKind::Class | TypeKind::Struct)
        {
            return None;
        }
        let public = |m: &&EcmaMember| m.signature.starts_with("public") && !m.is_explicit_impl();
        let tps = self.own_type_params();
        let word = |tp: &str| -> Option<(String, [&'static str; 3])> {
            let cs = self.subst(tp, "");
            match cs.as_str() {
                "int" => Some((cs, ["1", "2", "3"])),
                "string" => Some((cs, [r#""a""#, r#""b""#, r#""c""#])),
                _ => None,
            }
        };
        match tps.as_slice() {
            [e] => {
                let (cs, items) = word(e)?;
                let ienum = format!("System.Collections.Generic.IEnumerable<{e}>");
                let from_items =
                    self.et.members.iter().filter(public).any(|m| {
                        m.kind == MemberKind::Constructor && m.param_types == [ienum.clone()]
                    });
                if from_items {
                    let list = self.collection(&cs, "items", b)?;
                    return Some(format!("new {t}({list})"));
                }
                let add = self.et.members.iter().filter(public).any(|m| {
                    m.kind == MemberKind::Method
                        && m.name == "Add"
                        && !m.signature.contains("static ")
                        && m.param_types == [e.clone()]
                });
                (add && self.has_default_ctor())
                    .then(|| format!("new {t} {{ {} }}", items.join(", ")))
            }
            [k, v] => {
                let (_, keys) = word(k)?;
                let (vcs, vals) = word(v)?;
                let vals = if vcs == "string" {
                    [r#""one""#, r#""two""#, r#""three""#]
                } else {
                    vals
                };
                let add = self.et.members.iter().filter(public).any(|m| {
                    m.kind == MemberKind::Method
                        && m.name == "Add"
                        && !m.signature.contains("static ")
                        && m.param_types == [k.clone(), v.clone()]
                });
                (add && self.has_default_ctor()).then(|| {
                    let pairs: Vec<String> = keys
                        .iter()
                        .zip(vals)
                        .map(|(k, v)| format!("{{ {k}, {v} }}"))
                        .collect();
                    format!("new {t} {{ {} }}", pairs.join(", "))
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
    fn func_lambda(params: &[String], ret: &str) -> Option<String> {
        let p: Vec<&str> = params.iter().map(String::as_str).collect();
        Some(
            match (p.as_slice(), ret) {
                ([e], "bool") => return Some(Self::predicate(e, false)),
                (["int"], "int") => "x => x * 2",
                (["int"], "string") => "x => x.ToString()",
                (["string"], "int") => "x => x.Length",
                (["string"], "string") => "x => x.ToUpper()",
                (["int", "int"], "bool") | (["string", "string"], "bool") => "(x, y) => x == y",
                (["int", "int"], "int") => "(x, y) => x + y",
                (["string", "string"], "string") => "(x, y) => x + y",
                _ => return None,
            }
            .into(),
        )
    }

    /// Method type parameters that cannot be inferred from arguments need explicit type arguments.
    fn explicit_type_args(&self, m: &EcmaMember) -> String {
        let marker = format!("{}<", base_name(&m.name));
        let Some(i) = m.signature.find(&marker) else {
            return String::new();
        };
        let rest = &m.signature[i + marker.len()..];
        let Some(end) = rest.find('>') else {
            return String::new();
        };
        let gens: Vec<&str> = rest[..end]
            .split(',')
            .map(|g| {
                g.trim()
                    .trim_start_matches("in ")
                    .trim_start_matches("out ")
            })
            .collect();
        let inferable = gens.iter().all(|g| {
            m.param_types
                .iter()
                .any(|t| t.split(|c: char| !c.is_alphanumeric()).any(|w| w == *g))
        });
        if inferable {
            String::new()
        } else {
            format!(
                "<{}>",
                gens.iter()
                    .map(|g| self.subst(g, &m.signature))
                    .collect::<Vec<_>>()
                    .join(", ")
            )
        }
    }

    fn member_builder(&self, m: &EcmaMember, edge: Option<&Edge>) -> Option<Builder> {
        self.kept.borrow_mut().clear();
        if m.param_names.len() != m.param_types.len() {
            return None;
        }
        // Explicit implementations take the interface's parameter names, which differ from the docs.
        if edge.is_some() && m.is_explicit_impl() {
            return None;
        }
        // Explicit interface implementations are called through a cast to the interface.
        let explicit = if m.is_explicit_impl() {
            if m.signature.contains("static ") {
                return None;
            }
            let (iface, name) = split_explicit(&m.name)?;
            Some((self.cs_type(iface, &m.signature), name.to_string()))
        } else {
            None
        };
        // Static abstract/virtual interface members are called through a constrained type parameter.
        let iface_static = self.et.kind == TypeKind::Interface
            && (m.signature.contains("static abstract ")
                || m.signature.contains("static virtual "));
        let public =
            m.signature.trim_start().starts_with("public") || explicit.is_some() || iface_static;
        if !public
            || !substitutable(&m.signature)
            || (!iface_static && !substitutable(&self.et.signature))
        {
            return None;
        }
        let mut generic_self = None;
        if iface_static {
            let mut tps = self.own_type_params();
            if tps.is_empty() {
                tps.push("TSelf".into());
            }
            self.kept.borrow_mut().extend(tps.iter().cloned());
            let where_clauses = self.static_iface_where(&tps[0]);
            generic_self = Some((tps.join(", "), where_clauses, tps[0].clone()));
        }
        if m.param_types.iter().any(|t| {
            t.contains('*')
                || t.contains("TypedReference")
                || t.contains("ArgIterator")
                || t.contains("RuntimeArgumentHandle")
        }) || m.signature.contains("__arglist")
            || m.return_type.as_deref().is_some_and(|r| r.contains('*'))
        {
            return None;
        }
        let mut b = Builder::default();
        if let Some((tps, where_clauses, _)) = &generic_self {
            b.generic = Some((tps.clone(), where_clauses.clone()));
        }
        let mods = param_modifiers(&m.signature, m.param_types.len());
        let is_static = m.signature.contains("static ")
            || m.signature.contains(" const ")
            || self.et.kind == TypeKind::Enum;
        let mut args = Vec::new();
        let mut ext_receiver = None;
        // Out variables and local arguments, shown after the call.
        let mut outs: Vec<(String, String)> = Vec::new();
        let mut locals: Vec<(String, String)> = Vec::new();
        for (i, (pname, full)) in m.param_names.iter().zip(&m.param_types).enumerate() {
            let name = safe_name(pname);
            let cs = self.cs_type(full, &m.signature);
            let modifier = mods.get(i).copied().unwrap_or("");
            if modifier == "out" {
                b.names.insert(name.clone());
                args.push(format!("out var {name}"));
                outs.push((name, full.clone()));
                continue;
            }
            let mut v = self.value(&cs, Some(full), pname, &mut b);
            if let Some(e) = edge
                && e.param.as_deref() == Some(pname.as_str())
            {
                v = self.edge_value(e.kind, &cs).or(v);
            }
            // Simple literals go straight into the call; operators keep variables so the
            // expression reads `left + right`, and `ref`/`this` need a variable.
            let inline = m.kind != MemberKind::Operator
                && !matches!(modifier, "ref" | "this")
                && v.as_deref().is_some_and(inlinable);
            if inline {
                let lit = typed_literal(&cs, v.as_deref().unwrap_or_default());
                let named = lit == "true"
                    || lit == "false"
                    || (m.param_types.len() > 1 && is_numeric_literal(&lit));
                let is_indexer = m.signature.contains("this[");
                args.push(if named && !is_indexer {
                    format!("{name}: {lit}")
                } else {
                    lit
                });
                continue;
            }
            if v.is_some() {
                locals.push((name.clone(), cs.clone()));
            }
            b.declare(&cs, &name, v);
            match modifier {
                "ref" => args.push(format!("ref {name}")),
                "this" if i == 0 => ext_receiver = Some(name),
                _ => args.push(name),
            }
        }
        let t = self.type_cs();
        // One receiver variable per example, declared the first time it is needed.
        let recv_name: RefCell<Option<String>> = RefCell::new(None);
        let receiver = |b: &mut Builder| -> String {
            if let Some(r) = &ext_receiver {
                r.clone()
            } else if let Some((_, _, first)) = &generic_self {
                first.clone()
            } else if is_static {
                t.clone()
            } else {
                let r = recv_name
                    .borrow_mut()
                    .get_or_insert_with(|| self.receiver(b))
                    .clone();
                match &explicit {
                    Some((iface, _)) => format!("(({iface}){r})"),
                    None => r,
                }
            }
        };
        let plain_receiver = ext_receiver.is_none()
            && generic_self.is_none()
            && explicit.is_none()
            && !is_static
            && m.kind != MemberKind::Constructor;
        // Declared before the call, so setup and call can be told apart (and, for an edge
        // case, the receiver stays outside the `try` block).
        if plain_receiver {
            receiver(&mut b);
        }
        let call_start = b.lines.len();
        // Member name as written at the call site.
        let mname: String = explicit
            .as_ref()
            .map(|(_, n)| n.clone())
            .unwrap_or_else(|| base_name(&m.name).to_string());
        let joined = args.join(", ");
        match m.kind {
            MemberKind::Constructor => {
                let v = b.unique(&camel(&self.simple()));
                b.names.insert(v.clone());
                b.lines.push(format!("var {v} = new {t}({joined});"));
                self.show_new(&mut b, &v);
            }
            MemberKind::Method => {
                let r = receiver(&mut b);
                let call = format!("{r}.{mname}{}({joined})", self.explicit_type_args(m));
                let call = if m.signature.contains(" async ")
                    || m.return_type.as_deref().is_some_and(|t| {
                        t.starts_with("System.Threading.Tasks.Task")
                            || t.starts_with("System.Threading.Tasks.ValueTask")
                    }) {
                    format!("await {call}")
                } else {
                    call
                };
                if m.return_type.is_some()
                    && !m.return_type.as_deref().is_some_and(|t| {
                        t == "System.Threading.Tasks.Task"
                            || t == "System.Threading.Tasks.ValueTask"
                    })
                {
                    // Factory-style methods are named after what they return: `var hashSet = ImmutableHashSet.Create(1);`
                    let factory = [
                        "Create", "From", "Parse", "Open", "Build", "New", "Clone", "Copy",
                    ]
                    .iter()
                    .any(|p| mname.starts_with(p));
                    let base = match m
                        .return_type
                        .as_deref()
                        .filter(|_| factory)
                        .and_then(|r| sig::type_refs(r).last().cloned())
                    {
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
                    let res = b.unique(&base);
                    b.lines.push(format!("var {res} = {call};"));
                    self.show(&mut b, &res, m.return_type.as_deref());
                } else {
                    b.lines.push(format!("{call};"));
                }
                // Show what the call changed: the receiver, or an array it filled.
                if plain_receiver
                    && (m.return_type.is_none() || is_mutator(&mname))
                    && let Some(r) = recv_name.borrow().as_deref()
                {
                    self.show_contents(&mut b, r, &t);
                }
                if is_mutator(&mname) {
                    for (name, cs) in &locals {
                        if cs.ends_with("[]") {
                            self.show_contents(&mut b, name, cs);
                        }
                    }
                }
            }
            MemberKind::Property => {
                if m.signature.contains("this[") && args.is_empty() {
                    return None; // indexer whose parameters are missing from the source data
                }
                let r = receiver(&mut b);
                let is_indexer =
                    m.signature.contains("this[") || (mname == "Item" && !args.is_empty());
                let access = if is_indexer {
                    format!("{r}[{joined}]")
                } else {
                    format!("{r}.{mname}")
                };
                let has_get = m.signature.contains("get;");
                let has_set = m.signature.contains("set;");
                if has_get {
                    let v = b.unique(&if is_indexer {
                        "item".to_string()
                    } else {
                        result_name(&mname)
                    });
                    b.lines.push(format!("var {v} = {access};"));
                    self.show(&mut b, &v, m.return_type.as_deref());
                } else if has_set {
                    let cs = self.cs_type(m.return_type.as_deref()?, &m.signature);
                    let v = self.value(&cs, m.return_type.as_deref(), &m.name, &mut b);
                    let name = b.unique("newValue");
                    b.declare(&cs, &name, v);
                    b.lines.push(format!("{access} = {name};"));
                } else {
                    return None;
                }
            }
            MemberKind::Field => {
                let r = receiver(&mut b);
                let v = b.unique(&result_name(&mname));
                b.lines.push(format!("var {v} = {r}.{mname};"));
                let field_type = if self.et.kind == TypeKind::Enum {
                    None
                } else {
                    m.return_type.as_deref()
                };
                self.show(&mut b, &v, field_type);
            }
            MemberKind::Event => {
                let r = receiver(&mut b);
                let handler_type = m
                    .return_type
                    .as_deref()
                    .map(|h| self.cs_type(h, ""))
                    .unwrap_or_else(|| "EventHandler".into());
                let base = generic_args(&handler_type).0;
                let h = if base.ends_with("EventHandler") {
                    "(sender, e) => { }".to_string()
                } else {
                    self.value(&handler_type, None, "handler", &mut b)?
                };
                b.lines.push(format!("{r}.{mname} += {h};"));
            }
            MemberKind::Operator => {
                let op = m.name.trim_start_matches("op_");
                let checked = op.starts_with("Checked");
                let op = op.trim_start_matches("Checked");
                let bin = match op {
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
                let un = match op {
                    "UnaryNegation" => "-",
                    "UnaryPlus" => "+",
                    "LogicalNot" => "!",
                    "OnesComplement" => "~",
                    _ => "",
                };
                let wrap = |e: String| if checked { format!("checked({e})") } else { e };
                let res = b.unique("result");
                if !bin.is_empty() && args.len() == 2 {
                    b.lines.push(format!(
                        "var {res} = {};",
                        wrap(format!("{} {bin} {}", args[0], args[1]))
                    ));
                } else if !un.is_empty() && args.len() == 1 {
                    b.lines
                        .push(format!("var {res} = {};", wrap(format!("{un}{}", args[0]))));
                } else if (op == "Implicit" || op == "Explicit") && args.len() == 1 {
                    let target = self.cs_type(m.return_type.as_deref()?, &m.signature);
                    if op == "Implicit" {
                        b.lines.push(format!("{target} {res} = {};", args[0]));
                    } else {
                        b.lines.push(format!(
                            "var {res} = {};",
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
            self.show(&mut b, name, Some(full));
        }
        if let Some(e) = edge
            && let Some(catch) = &e.catch
        {
            let body = b.lines.split_off(call_start);
            if body.is_empty() {
                return None;
            }
            let inner = body
                .join("\n")
                .lines()
                .map(|l| format!("    {l}"))
                .collect::<Vec<_>>()
                .join("\n");
            let print = if e.kind == EdgeKind::Null {
                "ex.ParamName"
            } else {
                "ex.Message"
            };
            b.lines.push(format!(
                "try\n{{\n{inner}\n}}\ncatch ({} ex)\n{{\n    Console.WriteLine({print});\n}}",
                self.cs_type(catch, "")
            ));
        }
        // A blank line between the setup and the call.
        if call_start > 0 && b.lines.len() > call_start {
            b.lines.insert(call_start, String::new());
        }
        Some(b)
    }

    /// Whether `Console.WriteLine` of a value of this type says something useful.
    fn printable(&self, cs: &str, full: &str) -> bool {
        matches!(
            cs,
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
        ) || cs.starts_with("KeyValuePair<")
            || self.kind_of(full) == Some(TypeKind::Enum)
    }

    /// Print a result: the value itself, or its items joined for collections.
    fn show(&self, b: &mut Builder, var: &str, ty: Option<&str>) {
        let Some(mut ty) = ty else { return };
        ty = ty.trim_end_matches(['?', '&']);
        // `await` already unwrapped the task.
        for prefix in [
            "System.Threading.Tasks.Task<",
            "System.Threading.Tasks.ValueTask<",
        ] {
            if let Some(inner) = ty.strip_prefix(prefix).and_then(|r| r.strip_suffix('>')) {
                ty = inner;
            }
        }
        let used = self.used_ns.borrow().clone();
        let cs = self.cs_type(ty, "");
        let cs = cs.trim_end_matches('?');
        if self.printable(cs, ty) {
            b.lines.push(format!("Console.WriteLine({var});"));
        } else if enumerable_cs(cs) {
            b.lines
                .push(format!("Console.WriteLine(string.Join(\", \", {var}));"));
        } else {
            *self.used_ns.borrow_mut() = used;
        }
    }

    /// Print the items of a collection (or the text of a builder) after it changed.
    fn show_contents(&self, b: &mut Builder, var: &str, cs: &str) {
        if enumerable_cs(cs) {
            b.lines
                .push(format!("Console.WriteLine(string.Join(\", \", {var}));"));
        } else if cs == "StringBuilder" {
            b.lines.push(format!("Console.WriteLine({var});"));
        }
    }

    /// After a constructor: the new object's contents, or one telling property.
    fn show_new(&self, b: &mut Builder, var: &str) {
        let cs = self.type_cs();
        if enumerable_cs(&cs) || cs == "StringBuilder" {
            return self.show_contents(b, var, &cs);
        }
        for name in [
            "Count", "Length", "Name", "Value", "Key", "Message", "IsEmpty",
        ] {
            let prop = self.et.members.iter().find(|p| {
                p.kind == MemberKind::Property
                    && p.name == name
                    && p.signature.starts_with("public")
                    && !p.signature.contains("static ")
                    && p.signature.contains("get;")
            });
            if let Some(p) = prop
                && let Some(rt) = p.return_type.as_deref()
            {
                let pcs = self.cs_type(rt, &p.signature);
                if self.printable(&pcs, rt) {
                    b.lines.push(format!("Console.WriteLine({var}.{name});"));
                    return;
                }
            }
        }
    }

    pub fn member_example(&self, m: &EcmaMember) -> Option<String> {
        self.used_ns.borrow_mut().clear();
        // An attribute's constructor is used by applying it; its other members are only read
        // back through reflection, which is not how anyone uses them day to day.
        if self.attribute_short_name().is_some() && !m.signature.contains("static ") {
            return match m.kind {
                MemberKind::Constructor => self.attribute_example(Some(m)),
                _ => None,
            };
        }
        let b = self.member_builder(m, None)?;
        Some(self.done(b))
    }

    /// The value that triggers an edge case for a parameter of C# type `cs`.
    fn edge_value(&self, kind: EdgeKind, cs: &str) -> Option<String> {
        let int = matches!(cs, "int" | "long" | "short" | "sbyte");
        Some(match kind {
            EdgeKind::Null => format!("({cs})null"),
            EdgeKind::Negative if int => "-1".into(),
            EdgeKind::Missing if cs == "string" => r#""missing""#.into(),
            EdgeKind::Missing if int => "99".into(),
            EdgeKind::BadFormat if cs == "string" => r#""not a number""#.into(),
            EdgeKind::MissingFile if cs == "string" => r#""missing.txt""#.into(),
            EdgeKind::Empty
                if cs.ends_with("[]")
                    || cs.starts_with("IEnumerable<")
                    || cs.starts_with("List<") =>
            {
                "[]".into()
            }
            EdgeKind::NotFound => match generic_args(cs) {
                ("Predicate", a) | ("Func", a) if a.len() == 1 || cs.starts_with("Predicate") => {
                    Self::predicate(&a[0], true)
                }
                _ if cs == "int" => "99".into(),
                _ if cs == "string" => r#""z""#.into(),
                _ => return None,
            },
            _ => return None,
        })
    }

    /// Whether `null` is a sensible argument for a parameter of this type.
    fn ref_like(&self, cs: &str, full: &str) -> bool {
        if cs == "string" || cs == "object" || cs.ends_with("[]") {
            return true;
        }
        let (base, args) = generic_args(cs);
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
    fn edge_plans(&self, m: &EcmaMember) -> Vec<Edge> {
        let cs_of = |name: &str| -> Option<(String, &String)> {
            let i = m.param_names.iter().position(|n| n == name)?;
            Some((
                self.cs_type(&m.param_types[i], &m.signature),
                &m.param_types[i],
            ))
        };
        let mods = param_modifiers(&m.signature, m.param_types.len());
        let mut out: Vec<Edge> = Vec::new();
        let mut push = |kind, param: Option<&str>, catch: Option<&str>, caption: String| {
            if !out
                .iter()
                .any(|e| e.catch == catch.map(str::to_string) && e.kind == kind)
            {
                out.push(Edge {
                    kind,
                    param: param.map(str::to_string),
                    catch: catch.map(str::to_string),
                    caption,
                });
            }
        };
        for (ty, refs, text) in doc_exceptions(&m.docs) {
            let short = ty.rsplit('.').next().unwrap_or(&ty).to_string();
            let param = refs.iter().find(|r| m.param_names.contains(r)).cloned();
            let when = |what: &str, p: &str| {
                format!("When <code>{p}</code> {what}, <code>{short}</code> is thrown:")
            };
            match (ty.as_str(), param) {
                ("System.ArgumentNullException", Some(p)) => {
                    if let Some((cs, full)) = cs_of(&p)
                        && self.ref_like(&cs, full)
                    {
                        let c = when("is <code>null</code>", &p);
                        push(EdgeKind::Null, Some(&p), Some(&ty), c);
                    }
                }
                ("System.ArgumentOutOfRangeException", Some(p)) => {
                    if let Some((cs, _)) = cs_of(&p)
                        && matches!(cs.as_str(), "int" | "long" | "short")
                    {
                        let c = when("is negative", &p);
                        push(EdgeKind::Negative, Some(&p), Some(&ty), c);
                    }
                }
                ("System.Collections.Generic.KeyNotFoundException", Some(p)) => {
                    let c = when("is not in the collection", &p);
                    push(EdgeKind::Missing, Some(&p), Some(&ty), c);
                }
                ("System.FormatException", Some(p)) if m.name.starts_with("Parse") => {
                    let c = when("is not valid text", &p);
                    push(EdgeKind::BadFormat, Some(&p), Some(&ty), c);
                }
                (
                    "System.IO.FileNotFoundException" | "System.IO.DirectoryNotFoundException",
                    Some(p),
                ) if ty.ends_with("FileNotFoundException") => {
                    let c = when("names a file that does not exist", &p);
                    push(EdgeKind::MissingFile, Some(&p), Some(&ty), c);
                }
                ("System.InvalidOperationException", _) if text.contains("empty") => {
                    let recv = self.type_cs();
                    let c = "On an empty collection, <code>System.InvalidOperationException</code> is thrown:"
                        .to_string();
                    if mods.first() == Some(&"this") {
                        let first = m.param_names[0].clone();
                        push(EdgeKind::Empty, Some(&first), Some(&ty), c);
                    } else if enumerable_cs(&recv) && !m.signature.contains("static ") {
                        push(EdgeKind::Empty, None, Some(&ty), c);
                    }
                }
                _ => {}
            }
        }
        let base = base_name(&m.name);
        if base.starts_with("Try") && mods.contains(&"out") {
            let key = m.param_names.iter().zip(&m.param_types).find(|(n, t)| {
                let n = n.to_lowercase();
                (t.ends_with("String") || t.ends_with("Int32"))
                    && !["provider", "style", "format", "culture"]
                        .iter()
                        .any(|s| n.contains(s))
            });
            if let Some((n, t)) = key {
                let kind = if base.starts_with("TryParse") && t.ends_with("String") {
                    EdgeKind::BadFormat
                } else {
                    EdgeKind::Missing
                };
                push(
                    kind,
                    Some(n),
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
            && !m.signature.contains("static ")
            && enumerable_cs(&self.type_cs())
        {
            let target = m.param_names.iter().zip(&m.param_types).find(|(_, t)| {
                let cs = self.cs_type(t, &m.signature);
                self.edge_value(EdgeKind::NotFound, &cs).is_some()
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
        out.truncate(2);
        out
    }

    /// Edge-case examples for a member: (caption, code).
    pub fn member_edge_examples(&self, m: &EcmaMember) -> Vec<(String, String)> {
        let mut out = Vec::new();
        if self.attribute_short_name().is_some() {
            // Bad attribute arguments fail at compile time, not with a catchable exception.
            return out;
        }
        for e in self.edge_plans(m) {
            self.used_ns.borrow_mut().clear();
            self.seed
                .set(!(e.kind == EdgeKind::Empty && e.param.is_none()));
            let b = self.member_builder(m, Some(&e));
            self.seed.set(true);
            if let Some(b) = b {
                out.push((e.caption.clone(), self.done(b)));
            }
        }
        out
    }

    /// Pick the simplest public member of a kind, preferring non-generic, non-obsolete ones.
    fn simplest(&self, kind: MemberKind, instance: Option<bool>) -> Option<&EcmaMember> {
        self.et
            .members
            .iter()
            .filter(|m| {
                m.kind == kind && !m.is_explicit_impl() && m.signature.starts_with("public")
            })
            .filter(|m| instance.is_none_or(|inst| inst != m.signature.contains("static ")))
            .filter(|m| {
                !matches!(
                    m.name.as_str(),
                    "Equals"
                        | "GetHashCode"
                        | "GetType"
                        | "ToString"
                        | "Finalize"
                        | "MemberwiseClone"
                        | "Deconstruct"
                )
            })
            .min_by_key(|m| {
                (
                    m.obsolete.is_some(),
                    m.signature.contains('<'),
                    m.param_types.len(),
                    m.name.len(),
                )
            })
    }

    /// `GeneratedRegex` for `GeneratedRegexAttribute`, when the type is an attribute class.
    fn attribute_short_name(&self) -> Option<String> {
        let name = self.type_cs();
        let short = name.strip_suffix("Attribute").filter(|s| !s.is_empty())?;
        // `XAttribute` is an XML node, not an attribute: follow the base types to
        // `System.Attribute`. A base outside the model is judged by its name.
        let mut base = self.et.base.clone();
        let derives = loop {
            match base.as_deref() {
                Some("System.Attribute") => break true,
                Some(b) => match self.model.by_docid.get(b) {
                    Some(&i) => base = self.model.types[i].base.clone(),
                    None => break b.ends_with("Attribute"),
                },
                None => break false,
            }
        };
        let usable = derives
            && self.et.kind == TypeKind::Class
            && !short.contains('<')
            && !self.et.signature.contains("abstract ")
            && !self.et.signature.contains("static ");
        usable.then(|| short.to_string())
    }

    /// Attributes are applied, not constructed: `[JsonPropertyName("name")]` on a property.
    /// Uses `ctor`'s arguments, or the most readable public constructor. Attributes with one
    /// idiomatic use (`[GeneratedRegex]` on a partial property, `[Flags]` on a flags enum...)
    /// get that; the rest go on the first target their `[AttributeUsage]` allows.
    fn attribute_example(&self, ctor: Option<&EcmaMember>) -> Option<String> {
        let short = self.attribute_short_name()?;
        let short = short.as_str();
        let mut b = Builder::default();
        // Only public constructors can be applied; protected ones are for derived attributes.
        let ctors: Vec<&EcmaMember> = match ctor {
            Some(m) => vec![m],
            None => self.et.members.iter().collect(),
        }
        .into_iter()
        .filter(|m| m.kind == MemberKind::Constructor && m.signature.starts_with("public"))
        .collect();
        // Attribute arguments must be constants: literals, enum members or `typeof`.
        let args = ctors
            .into_iter()
            .filter_map(|m| {
                m.param_types
                    .iter()
                    .zip(&m.param_names)
                    .map(|(full, pname)| {
                        let cs = self.cs_type(full, &m.signature);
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
                            // Hand-picked, so already a valid attribute argument.
                            return Some(known);
                        }
                        let v = self.value(&cs, Some(full), pname, &mut b)?;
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
            // One argument reads best (`[Obsolete("...")]`), then none (`[Required]`), then more.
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
                b.usings.insert("System.Text.Json");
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
                b.usings.insert("System.Text.RegularExpressions");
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
        b.lines.push(code);
        Some(self.done(b))
    }

    /// `attr` on the first target its `[AttributeUsage]` allows (none declared means all).
    fn attribute_on_target(&self, attr: &str) -> Option<String> {
        let usage = self
            .et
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
        self.used_ns.borrow_mut().clear();
        if !substitutable(&self.et.signature) {
            return None;
        }
        let t = self.type_cs();
        let simple = self.simple();
        match self.et.kind {
            TypeKind::Enum => {
                let first = self
                    .et
                    .members
                    .iter()
                    .find(|m| m.kind == MemberKind::Field && m.name != "value__")?;
                let mut b = Builder::default();
                let v = camel(&self.simple());
                b.lines.push(format!("var {v} = {t}.{};", first.name));
                b.lines.push(format!("Console.WriteLine({v});"));
                Some(self.done(b))
            }
            TypeKind::Delegate => {
                let sig_text = &self.et.signature;
                let list = param_list(sig_text)?;
                let pieces = split_top(list);
                let mut before = sig_text[..sig_text.find('(')?].trim_end();
                if before.ends_with('>') {
                    // drop the delegate's own generic parameter list: `Action<in T>`
                    before = &before[..before.rfind('<')?];
                }
                let words: Vec<&str> = before.split_whitespace().collect();
                let ret = words.get(words.len().checked_sub(2)?)?;
                let ret_cs = self.cs_type(ret, sig_text);
                let mut b = Builder::default();
                let body = if ret_cs == "void" {
                    "{ }".to_string()
                } else {
                    self.value(&ret_cs, None, "result", &mut b)?
                };
                let lambda = format!("{} => {body}", lambda_params(pieces.len()));
                b.lines.push(format!("{t} handler = {lambda};"));
                let mut args = Vec::new();
                for p in &pieces {
                    let ws: Vec<&str> = p
                        .split_whitespace()
                        .filter(|w| {
                            !matches!(*w, "in" | "ref" | "out" | "params" | "scoped" | "this")
                        })
                        .collect();
                    let (pname, pty) = (ws.last()?, ws[..ws.len() - 1].join(" "));
                    let cs = self.cs_type(&pty, sig_text);
                    let name = b.unique(&safe_name(pname));
                    let v = self.value(&cs, None, pname, &mut b);
                    b.declare(&cs, &name, v);
                    args.push(name);
                }
                if p_has_byref(&pieces) {
                    return Some(self.done(b));
                }
                let call = format!("handler({})", args.join(", "));
                if ret_cs == "void" {
                    b.lines.push(format!("{call};"));
                } else {
                    b.lines.push(format!("var result = {call};"));
                }
                Some(self.done(b))
            }
            _ => {
                if self.attribute_short_name().is_some() {
                    return self.attribute_example(None);
                }
                let is_static_class = self.et.signature.contains("static class");
                let is_exception = simple.ends_with("Exception")
                    && self.et.kind == TypeKind::Class
                    && !self.et.signature.contains("abstract ");
                if is_exception {
                    let msg_ctor = self.et.members.iter().any(|m| {
                        m.kind == MemberKind::Constructor
                            && m.signature.starts_with("public")
                            && m.param_types == ["System.String"]
                    });
                    let arg = if msg_ctor {
                        "\"Something went wrong.\""
                    } else {
                        ""
                    };
                    if msg_ctor || self.has_default_ctor() {
                        let mut b = Builder::default();
                        b.lines.push(format!(
                            "try\n{{\n    throw new {t}({arg});\n}}\ncatch ({t} e)\n{{\n    Console.WriteLine(e.Message);\n}}"
                        ));
                        return Some(self.done(b));
                    }
                }
                if !is_static_class
                    && !self.et.signature.contains("abstract ")
                    && self.et.kind != TypeKind::Interface
                    && let Some(ctor) = self.simplest(MemberKind::Constructor, None)
                    && let Some(mut b) = self.member_builder(ctor, None)
                {
                    let v = camel(&simple);
                    if let Some(p) = self
                        .simplest(MemberKind::Property, Some(true))
                        .filter(|p| !p.signature.contains("this[") && p.signature.contains("get;"))
                        && b.names.contains(&v)
                        && b.params.is_empty()
                    {
                        b.lines.push(format!("Console.WriteLine({v}.{});", p.name));
                    }
                    return Some(self.done(b));
                }
                // static classes, interfaces, abstract types: show the simplest method, else property
                let m = self
                    .simplest(MemberKind::Method, None)
                    .and_then(|m| self.member_builder(m, None).map(|b| (m, b)))
                    .or_else(|| {
                        self.simplest(MemberKind::Property, None)
                            .and_then(|m| self.member_builder(m, None).map(|b| (m, b)))
                    });
                m.map(|(_, b)| self.done(b))
            }
        }
    }
}

/// True when every `where` constraint in a signature is satisfied by our substitutes
/// (`int`, or `string` for `class`). Interface/base-type constraints are not.
fn substitutable(sig: &str) -> bool {
    let mut rest = sig;
    while let Some(i) = rest.find(" where ") {
        rest = &rest[i + 7..];
        let clause = rest.split(" where ").next().unwrap_or(rest);
        let Some((_, constraints)) = clause.split_once(':') else {
            continue;
        };
        let constraints =
            constraints.trim_end_matches(|c: char| c == ';' || c == '{' || c.is_whitespace());
        let ok = split_top(constraints).iter().all(|c| {
            matches!(
                c.as_str(),
                "struct"
                    | "class"
                    | "class?"
                    | "notnull"
                    | "unmanaged"
                    | "new()"
                    | "allows ref struct"
            ) || c.starts_with("IComparable")
                || c.starts_with("IEquatable")
        });
        if !ok {
            return false;
        }
    }
    true
}

/// Values short enough to pass directly as an argument.
fn inlinable(v: &str) -> bool {
    !(v.starts_with('[')
        || v == "default"
        || v.contains("=>")
        || v.starts_with("new Dictionary")
        || v.starts_with("new KeyValuePair"))
}

fn is_numeric_literal(v: &str) -> bool {
    let v = v
        .trim_start_matches(['(', '-'])
        .trim_start_matches(|c: char| c.is_ascii_alphabetic())
        .trim_start_matches(')');
    v.chars().next().is_some_and(|c| c.is_ascii_digit())
}

/// Integer literals typed so overload resolution picks the documented overload
/// (`1L` for `long`, `(byte)1` for `byte`, …).
fn typed_literal(cs: &str, v: &str) -> String {
    if !v.chars().all(|c| c.is_ascii_digit()) {
        return v.to_string();
    }
    match cs {
        "long" => format!("{v}L"),
        "uint" => format!("{v}u"),
        "ulong" => format!("{v}UL"),
        "short" | "ushort" | "byte" | "sbyte" | "nint" | "nuint" => format!("({cs}){v}"),
        _ => v.to_string(),
    }
}

/// Name a result after the member: `GetProperties` -> `properties`, `IsFixedSize` -> `isFixedSize`.
fn result_name(member: &str) -> String {
    if member == "ToString" {
        return "text".into();
    }
    let mut n = member;
    for prefix in ["Get", "To"] {
        if let Some(rest) = n.strip_prefix(prefix)
            && rest.chars().next().is_some_and(|c| c.is_ascii_uppercase())
        {
            n = rest;
        }
    }
    let name = camel(n);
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
    for (i, c) in name.char_indices() {
        match c {
            '<' => depth += 1,
            '>' => depth -= 1,
            '.' if depth == 0 => split = Some(i),
            _ => {}
        }
    }
    let i = split?;
    Some((&name[..i], &name[i + 1..]))
}

/// ECMA member names carry generic parameters: `GetFieldValue<T>` -> `GetFieldValue`.
fn base_name(name: &str) -> &str {
    name.split('<').next().unwrap_or(name)
}

fn p_has_byref(pieces: &[String]) -> bool {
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
fn enumerable_cs(cs: &str) -> bool {
    if let Some(elem) = cs.strip_suffix("[]") {
        return !elem.is_empty() && !elem.contains('[');
    }
    if cs.ends_with(".KeyCollection") || cs.ends_with(".ValueCollection") {
        return true;
    }
    let (base, args) = generic_args(cs);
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
    .any(|p| name.starts_with(p))
}

/// `<exception cref="T:…">…</exception>` entries of a member's docs: (type, `paramref` names, lowercase text).
fn doc_exceptions(docs: &str) -> Vec<(String, Vec<String>, String)> {
    let mut out = Vec::new();
    let mut rest = docs;
    while let Some(i) = rest.find("<exception ") {
        rest = &rest[i + 11..];
        let end = rest.find("</exception>").unwrap_or(rest.len());
        let (seg, after) = rest.split_at(end);
        rest = after;
        let Some(c) = seg.find("cref=\"") else {
            continue;
        };
        let ty = seg[c + 6..].split('"').next().unwrap_or("");
        let ty = ty.strip_prefix("T:").unwrap_or(ty).to_string();
        let mut refs = Vec::new();
        let mut s = seg;
        while let Some(p) = s.find("<paramref name=\"") {
            s = &s[p + 16..];
            if let Some(n) = s.split('"').next() {
                refs.push(n.to_string());
            }
        }
        out.push((ty, refs, seg.to_lowercase()));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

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
        assert!(enumerable_cs("int[]"));
        assert!(enumerable_cs("List<int>"));
        assert!(enumerable_cs("Dictionary<string, int>.KeyCollection"));
        assert!(!enumerable_cs("string"));
        assert!(!enumerable_cs("int[][]"));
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
        assert_eq!(Gen::predicate("int", false), "x => x > 1");
        assert_eq!(Gen::predicate("int", true), "x => x > 99");
        assert_eq!(
            Gen::func_lambda(&["string".into()], "int").as_deref(),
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
        let et = crate::ecma::parse_type(text, "net-10.0", ns, &members).unwrap();
        let model = Model {
            moniker: "net-10.0".into(),
            xml_root: Default::default(),
            types: Vec::new(),
            namespaces: [(ns.to_string(), Default::default())].into(),
            links: Default::default(),
            by_docid: Default::default(),
            missing_files: 0,
        };
        assert_eq!(
            Gen::new(&model, &et).type_example().unwrap(),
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
        let et = crate::ecma::parse_type(xml, "net-10.0", "System", &members).unwrap();
        let model = Model {
            moniker: "net-10.0".into(),
            xml_root: Default::default(),
            types: Vec::new(),
            namespaces: Default::default(),
            links: Default::default(),
            by_docid: Default::default(),
            missing_files: 0,
        };
        let code = Gen::new(&model, &et)
            .member_example(&et.members[0])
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
        let et = crate::ecma::parse_type(xml, "net-10.0", ns, &members).unwrap();
        let model = Model {
            moniker: "net-10.0".into(),
            xml_root: Default::default(),
            types: Vec::new(),
            namespaces: [(ns.to_string(), Default::default())].into(),
            links: Default::default(),
            by_docid: Default::default(),
            missing_files: 0,
        };
        let g = Gen::new(&model, &et);
        let code = g.type_example().unwrap();
        assert!(
            code.contains(
                "[GeneratedRegex(@\"\\d+\")]\n    internal static partial Regex Digits { get; }"
            ),
            "{code}"
        );
        // The constructor is shown applied, never with `new`.
        assert_eq!(g.member_example(&et.members[0]).unwrap(), code);
        assert!(g.member_edge_examples(&et.members[0]).is_empty());
    }
}

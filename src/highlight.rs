//! Minimal C# syntax highlighter: keywords, strings, comments, numbers.
//! Identifiers can be turned into links through a callback (used to link
//! type names inside declarations, like rustdoc does).

pub fn escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 8);
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            _ => out.push(c),
        }
    }
    out
}

pub const KEYWORDS: &[&str] = &[
    "abstract",
    "add",
    "alias",
    "allows",
    "and",
    "args",
    "as",
    "ascending",
    "async",
    "await",
    "base",
    "bool",
    "break",
    "by",
    "byte",
    "case",
    "catch",
    "char",
    "checked",
    "class",
    "const",
    "continue",
    "decimal",
    "default",
    "delegate",
    "descending",
    "do",
    "double",
    "dynamic",
    "else",
    "enum",
    "equals",
    "event",
    "explicit",
    "extension",
    "extern",
    "false",
    "field",
    "file",
    "finally",
    "fixed",
    "float",
    "for",
    "foreach",
    "from",
    "get",
    "global",
    "goto",
    "group",
    "if",
    "implicit",
    "in",
    "init",
    "int",
    "interface",
    "internal",
    "into",
    "is",
    "join",
    "let",
    "lock",
    "long",
    "managed",
    "nameof",
    "namespace",
    "new",
    "nint",
    "not",
    "notnull",
    "nuint",
    "null",
    "object",
    "on",
    "operator",
    "or",
    "orderby",
    "out",
    "override",
    "params",
    "partial",
    "private",
    "protected",
    "public",
    "readonly",
    "record",
    "ref",
    "remove",
    "required",
    "return",
    "sbyte",
    "scoped",
    "sealed",
    "select",
    "set",
    "short",
    "sizeof",
    "stackalloc",
    "static",
    "string",
    "struct",
    "switch",
    "this",
    "throw",
    "true",
    "try",
    "typeof",
    "uint",
    "ulong",
    "unchecked",
    "unmanaged",
    "unsafe",
    "ushort",
    "using",
    "value",
    "var",
    "virtual",
    "void",
    "volatile",
    "when",
    "where",
    "while",
    "with",
    "yield",
];

fn is_keyword(w: &str) -> bool {
    KEYWORDS.binary_search(&w).is_ok()
}

/// Highlight C# code. `link(word)` may return `(href, css_class)` for identifiers and keywords.
pub fn csharp(code: &str, link: &dyn Fn(&str) -> Option<(String, &'static str)>) -> String {
    let chars: Vec<char> = code.chars().collect();
    let mut out = String::with_capacity(code.len() * 2);
    let mut i = 0;
    let n = chars.len();
    let span = |out: &mut String, class: &str, text: &str| {
        out.push_str("<span class=\"");
        out.push_str(class);
        out.push_str("\">");
        out.push_str(&escape(text));
        out.push_str("</span>");
    };
    while i < n {
        let c = chars[i];
        // comments
        if c == '/' && i + 1 < n && chars[i + 1] == '/' {
            let start = i;
            while i < n && chars[i] != '\n' {
                i += 1;
            }
            span(
                &mut out,
                "comment",
                &chars[start..i].iter().collect::<String>(),
            );
            continue;
        }
        if c == '/' && i + 1 < n && chars[i + 1] == '*' {
            let start = i;
            i += 2;
            while i + 1 < n && !(chars[i] == '*' && chars[i + 1] == '/') {
                i += 1;
            }
            i = (i + 2).min(n);
            span(
                &mut out,
                "comment",
                &chars[start..i].iter().collect::<String>(),
            );
            continue;
        }
        // strings: "..", @"..", $"..", $@"..", '..'
        let str_start = if c == '"' || c == '\'' {
            Some(0)
        } else if (c == '@' || c == '$') && i + 1 < n && chars[i + 1] == '"' {
            Some(1)
        } else if (c == '$' || c == '@')
            && i + 2 < n
            && (chars[i + 1] == '@' || chars[i + 1] == '$')
            && chars[i + 2] == '"'
        {
            Some(2)
        } else {
            None
        };
        if let Some(prefix) = str_start {
            let start = i;
            let verbatim = chars[i..i + prefix].contains(&'@');
            i += prefix;
            let quote = chars[i];
            i += 1;
            while i < n {
                if chars[i] == '\\' && !verbatim {
                    i += 2;
                    continue;
                }
                if chars[i] == quote {
                    if verbatim && i + 1 < n && chars[i + 1] == quote {
                        i += 2;
                        continue;
                    }
                    i += 1;
                    break;
                }
                if chars[i] == '\n' && !verbatim {
                    break;
                }
                i += 1;
            }
            let i2 = i.min(n);
            span(
                &mut out,
                "string",
                &chars[start..i2].iter().collect::<String>(),
            );
            i = i2;
            continue;
        }
        if c.is_ascii_digit() {
            let start = i;
            while i < n && (chars[i].is_ascii_alphanumeric() || chars[i] == '.' || chars[i] == '_')
            {
                if chars[i] == '.' && !(i + 1 < n && chars[i + 1].is_ascii_digit()) {
                    break;
                }
                i += 1;
            }
            span(
                &mut out,
                "number",
                &chars[start..i].iter().collect::<String>(),
            );
            continue;
        }
        if c.is_alphabetic() || c == '_' {
            let start = i;
            while i < n && (chars[i].is_alphanumeric() || chars[i] == '_') {
                i += 1;
            }
            let word: String = chars[start..i].iter().collect();
            let kw = is_keyword(&word);
            if let Some((href, class)) = link(&word) {
                out.push_str(&format!("<a href=\"{}\" class=\"{class}\">", escape(&href)));
                if kw {
                    span(&mut out, "kw", &word);
                } else {
                    out.push_str(&escape(&word));
                }
                out.push_str("</a>");
            } else if kw {
                span(&mut out, "kw", &word);
            } else {
                out.push_str(&escape(&word));
            }
            continue;
        }
        let mut buf = [0u8; 4];
        out.push_str(&escape(c.encode_utf8(&mut buf)));
        i += 1;
    }
    out
}

pub fn csharp_plain(code: &str) -> String {
    csharp(code, &|_| None)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keywords_are_sorted() {
        let mut sorted = KEYWORDS.to_vec();
        sorted.sort();
        assert_eq!(sorted, KEYWORDS);
    }

    #[test]
    fn highlights_tokens() {
        let h = csharp_plain("public int X = 42; // hi\nvar s = \"a<b\";");
        assert!(h.contains(r#"<span class="kw">public</span>"#));
        assert!(h.contains(r#"<span class="number">42</span>"#));
        assert!(h.contains(r#"<span class="comment">// hi</span>"#));
        assert!(h.contains(r#"<span class="string">&quot;a&lt;b&quot;</span>"#));
    }

    #[test]
    fn links_identifiers() {
        let h = csharp("List<T> x", &|w| {
            (w == "List").then(|| ("l.html".to_string(), "class"))
        });
        assert!(h.starts_with(r#"<a href="l.html" class="class">List</a>&lt;T&gt;"#));
    }
}

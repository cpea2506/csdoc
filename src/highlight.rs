//! Minimal C# syntax highlighter: keywords, strings, comments, numbers.
//! Identifiers can be turned into links through a callback (used to link
//! type names inside declarations, like rustdoc does).

use std::fmt::Write as _;

pub fn escape(text: &str) -> String {
    let mut output = String::with_capacity(text.len() + 8);

    for ch in text.chars() {
        match ch {
            '&' => output.push_str("&amp;"),
            '<' => output.push_str("&lt;"),
            '>' => output.push_str("&gt;"),
            '"' => output.push_str("&quot;"),
            _ => output.push(ch),
        }
    }

    output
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

fn is_keyword(word: &str) -> bool {
    KEYWORDS.binary_search(&word).is_ok()
}

/// Highlight C# code. `link(word)` may return `(href, css_class)` for identifiers and keywords.
pub fn csharp(code: &str, link: &dyn Fn(&str) -> Option<(String, &'static str)>) -> String {
    let chars: Vec<char> = code.chars().collect();
    let mut output = String::with_capacity(code.len() * 2);
    let mut position = 0;

    while position < chars.len() {
        let ch = chars[position];

        if let Some((class, end)) = token_at(&chars, position) {
            write_span(&mut output, class, &text_of(&chars[position..end]));
            position = end;
        } else if ch.is_alphabetic() || ch == '_' {
            let end = word_end(&chars, position);
            write_word(&mut output, &text_of(&chars[position..end]), link);
            position = end;
        } else {
            let mut buffer = [0u8; 4];
            output.push_str(&escape(ch.encode_utf8(&mut buffer)));
            position += 1;
        }
    }

    output
}

fn text_of(chars: &[char]) -> String {
    chars.iter().collect()
}

fn write_span(output: &mut String, class: &str, text: &str) {
    output.push_str("<span class=\"");
    output.push_str(class);
    output.push_str("\">");
    output.push_str(&escape(text));
    output.push_str("</span>");
}

/// A keyword or identifier, linked when `link` knows it.
fn write_word(
    output: &mut String,
    word: &str,
    link: &dyn Fn(&str) -> Option<(String, &'static str)>,
) {
    let write_text = |output: &mut String| {
        if is_keyword(word) {
            write_span(output, "kw", word);
        } else {
            output.push_str(&escape(word));
        }
    };

    if let Some((href, class)) = link(word) {
        let _ = write!(output, "<a href=\"{}\" class=\"{class}\">", escape(&href));
        write_text(output);
        output.push_str("</a>");
    } else {
        write_text(output);
    }
}

/// The CSS class and end of the comment, string or number that starts at `start`, if any.
fn token_at(chars: &[char], start: usize) -> Option<(&'static str, usize)> {
    let ch = chars[start];
    let next = chars.get(start + 1).copied();

    if ch == '/' && next == Some('/') {
        Some(("comment", line_comment_end(chars, start)))
    } else if ch == '/' && next == Some('*') {
        Some(("comment", block_comment_end(chars, start)))
    } else if let Some(prefix) = string_prefix_length(chars, start) {
        Some(("string", string_end(chars, start, prefix)))
    } else if ch.is_ascii_digit() {
        Some(("number", number_end(chars, start)))
    } else {
        None
    }
}

fn line_comment_end(chars: &[char], start: usize) -> usize {
    chars[start..]
        .iter()
        .position(|&ch| ch == '\n')
        .map_or(chars.len(), |offset| start + offset)
}

fn block_comment_end(chars: &[char], start: usize) -> usize {
    let mut position = start + 2;

    while position + 1 < chars.len() && !(chars[position] == '*' && chars[position + 1] == '/') {
        position += 1;
    }

    (position + 2).min(chars.len())
}

/// Number of prefix characters before the opening quote of a string or char literal that
/// starts at `start` (`"`, `@"`, `$"`, `$@"`, `@$"`, `'`), or `None` if there is no literal.
fn string_prefix_length(chars: &[char], start: usize) -> Option<usize> {
    let at = |offset: usize| chars.get(start + offset).copied();
    let is_prefix = |ch: Option<char>| matches!(ch, Some('@' | '$'));

    if matches!(chars[start], '"' | '\'') {
        Some(0)
    } else if is_prefix(at(0)) && at(1) == Some('"') {
        Some(1)
    } else if is_prefix(at(0)) && is_prefix(at(1)) && at(2) == Some('"') {
        Some(2)
    } else {
        None
    }
}

/// End of the literal that starts at `start`. Regular strings end at a line break and honour
/// backslash escapes; verbatim (`@`) strings can span lines and escape a quote by doubling it.
fn string_end(chars: &[char], start: usize, prefix: usize) -> usize {
    let verbatim = chars[start..start + prefix].contains(&'@');
    let quote = chars[start + prefix];
    let mut position = start + prefix + 1;

    while position < chars.len() {
        if chars[position] == '\\' && !verbatim {
            position += 2;
            continue;
        }

        if chars[position] == quote {
            if verbatim && chars.get(position + 1) == Some(&quote) {
                position += 2;
                continue;
            }

            position += 1;
            break;
        }

        if chars[position] == '\n' && !verbatim {
            break;
        }

        position += 1;
    }

    position.min(chars.len())
}

fn number_end(chars: &[char], start: usize) -> usize {
    let mut position = start;

    while position < chars.len()
        && (chars[position].is_ascii_alphanumeric()
            || chars[position] == '.'
            || chars[position] == '_')
    {
        let is_member_access =
            chars[position] == '.' && !chars.get(position + 1).is_some_and(char::is_ascii_digit);

        if is_member_access {
            break;
        }

        position += 1;
    }

    position
}

fn word_end(chars: &[char], start: usize) -> usize {
    let mut position = start;

    while position < chars.len() && (chars[position].is_alphanumeric() || chars[position] == '_') {
        position += 1;
    }

    position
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
        sorted.sort_unstable();
        assert_eq!(sorted, KEYWORDS);
    }

    #[test]
    fn highlights_tokens() {
        let html = csharp_plain("public int X = 42; // hi\nvar s = \"a<b\";");
        assert!(html.contains(r#"<span class="kw">public</span>"#));
        assert!(html.contains(r#"<span class="number">42</span>"#));
        assert!(html.contains(r#"<span class="comment">// hi</span>"#));
        assert!(html.contains(r#"<span class="string">&quot;a&lt;b&quot;</span>"#));
    }

    #[test]
    fn links_identifiers() {
        let html = csharp("List<T> x", &|word| {
            (word == "List").then(|| ("l.html".to_string(), "class"))
        });
        assert!(html.starts_with(r#"<a href="l.html" class="class">List</a>&lt;T&gt;"#));
    }
}

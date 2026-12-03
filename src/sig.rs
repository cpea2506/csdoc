//! Renders C# declarations with linked type names.
//!
//! ECMA signatures use short names (`IList<T>`), while `<Base>`, `<Interfaces>`,
//! `<Parameter Type>` and `<ReturnType>` carry full names
//! (`System.Collections.Generic.IList<T>`). We collect short -> `DocId` pairs from
//! the full names and use them to link identifiers in the signature.

use crate::aliases;
use crate::docs::DocContext;
use crate::highlight;
use std::collections::HashMap;
use std::fmt::Write as _;

/// Parse full type names like `System.Collections.Generic.Dictionary<TKey,TValue>+KeyCollection[]`
/// and return every referenced (short name, `DocId`) pair, including generic arguments.
pub fn type_refs(text: &str) -> Vec<(String, String)> {
    let chars: Vec<char> = text.chars().collect();
    let mut output = Vec::new();
    let mut index = 0;

    while index < chars.len() {
        if chars[index].is_alphabetic() || chars[index] == '_' {
            parse_one(&chars, &mut index, &mut output);
        } else {
            index += 1;
        }
    }

    output
}

/// Parse one type starting at `position`; returns its `DocId`.
fn parse_one(chars: &[char], position: &mut usize, output: &mut Vec<(String, String)>) -> String {
    let mut docid = String::new();

    loop {
        // Name segments: letters, digits, `_`, `.` and a backtick.
        let start = *position;

        while *position < chars.len()
            && (chars[*position].is_alphanumeric() || matches!(chars[*position], '_' | '.' | '`'))
        {
            *position += 1;
        }

        docid.extend(&chars[start..*position]);
        // Generic arguments.
        if *position < chars.len() && chars[*position] == '<' {
            *position += 1;
            let mut arity = 0;

            loop {
                while *position < chars.len() && chars[*position] == ' ' {
                    *position += 1;
                }

                if *position >= chars.len() {
                    break;
                }

                if chars[*position] == '>' {
                    *position += 1;
                    break;
                }

                if chars[*position] == ',' {
                    *position += 1;
                    continue;
                }

                if chars[*position].is_alphabetic() || chars[*position] == '_' {
                    parse_one(chars, position, output);
                    arity += 1;
                } else {
                    *position += 1;
                }
            }

            if arity > 0 && !docid.contains('`') {
                let _ = write!(docid, "`{arity}");
            }
        }

        // A nested type continues after `+`.
        if *position < chars.len() && chars[*position] == '+' {
            *position += 1;
            docid.push('.');
            continue;
        }
        break;
    }

    // Array, pointer, by-reference and nullable suffixes.
    while *position < chars.len() && matches!(chars[*position], '[' | ']' | '&' | '*' | '?' | ',') {
        if chars[*position] == ',' && !(*position > 0 && chars[*position - 1] == '[') {
            break;
        }
        *position += 1;
    }

    if docid.contains('.') {
        let last = docid.rsplit('.').next().unwrap_or(&docid);
        let short = last.split('`').next().unwrap_or(last).to_string();
        output.push((short, docid.clone()));
    }

    docid
}

/// Render a signature with keyword highlighting and links.
pub fn render(signature: &str, full_names: &[&str], context: &DocContext) -> String {
    let mut map: HashMap<String, String> = HashMap::new();
    // Types named in `where T : System.IComparable<T>` constraints are linked too.
    let constraints: Vec<&str> = split_where(signature)
        .1
        .iter()
        .filter_map(|c| c.split_once(':').map(|(_, rest)| rest))
        .collect();

    for full in full_names.iter().chain(constraints.iter()) {
        for (short, docid) in type_refs(full) {
            map.entry(short).or_insert(docid);
        }
    }

    let link = |word: &str| -> Option<(String, &'static str)> {
        // `int` links to the System.Int32 page, like on learn.microsoft.com.
        let docid = aliases::docid(word).or_else(|| map.get(word).map(String::as_str))?;
        let target = context.model.resolve(docid)?;

        Some((format!("{}{}", context.root, target.url), target.class))
    };

    highlight::csharp(&pretty(signature), &link)
}

/// Split a signature into its head, its `where` clauses and whether it ends in `;`:
/// `public T Max<T> (T a) where T : class;` -> (`public T Max<T> (T a)`, [`where T : class`], true).
///
/// Only top-level ` where ` counts, so a `where` inside generic arguments or parameters is left alone.
fn split_where(signature: &str) -> (&str, Vec<&str>, bool) {
    let signature = signature.trim();
    let (body, semicolon) = match signature.strip_suffix(';') {
        Some(b) => (b.trim_end(), true),
        None => (signature, false),
    };
    let mut depth = 0i32;
    let mut starts = Vec::new();
    let mut prev = ' ';

    for (i, ch) in body.char_indices() {
        match ch {
            '<' | '(' | '[' | '{' => depth += 1,
            // `=>` and `->` are arrows, not closing angle brackets.
            '>' if prev == '=' || prev == '-' => {}
            '>' | ')' | ']' | '}' => depth -= 1,
            _ => {}
        }

        if depth == 0 && body[i..].starts_with(" where ") {
            starts.push(i);
        }
        prev = ch;
    }

    let Some(&first) = starts.first() else {
        return (body, Vec::new(), semicolon);
    };
    let clauses = starts
        .iter()
        .enumerate()
        .map(|(index, &start)| {
            body[start..starts.get(index + 1).copied().unwrap_or(body.len())].trim()
        })
        .collect();

    (&body[..first], clauses, semicolon)
}

/// Lay out a signature like rustdoc: the head (wrapped when long), then each `where`
/// clause on its own indented line at the bottom.
fn pretty(signature: &str) -> String {
    let (head, clauses, semicolon) = split_where(signature);
    let mut output = layout_head(head);

    for clause in clauses {
        output.push_str("\n    ");
        output.push_str(clause);
    }

    if semicolon {
        output.push(';');
    }

    output
}

/// Break long type declarations after `:` and `,` at the top level, like rustdoc's wrapped decls.
fn layout_head(signature: &str) -> String {
    let signature = signature.replace(" (", "(");

    if signature.chars().count() <= 100 {
        return signature;
    }

    let mut output = String::with_capacity(signature.len() + 32);
    let mut angle = 0i32;
    let mut paren = 0i32;
    let mut seen_paren = false;
    let mut after_colon = false;
    let mut chars = signature.chars().peekable();

    while let Some(c) = chars.next() {
        match c {
            '<' => angle += 1,
            '>' => angle -= 1,
            '(' => {
                paren += 1;
                output.push(c);

                if paren == 1 && angle == 0 && !seen_paren && chars.peek() != Some(&')') {
                    output.push_str("\n    ");
                }
                seen_paren = true;
                continue;
            }
            ')' => {
                paren -= 1;

                if paren == 0 && angle == 0 && !output.ends_with('(') && !output.contains("\n)") {
                    output.push('\n');
                }
            }
            _ => {}
        }

        // `class X : IA, IB` puts each base type on its own line.
        if c == ':' && angle == 0 && paren == 0 && !seen_paren && !after_colon {
            after_colon = true;
            output.truncate(output.trim_end().len());
            output.push_str("\n    :");
            continue;
        }

        let param_comma = c == ',' && angle == 0 && paren == 1;
        let base_comma = c == ',' && angle == 0 && paren == 0 && after_colon;

        if param_comma || base_comma {
            output.push_str(if base_comma { ",\n      " } else { ",\n    " });

            if chars.peek() == Some(&' ') {
                chars.next();
            }
            continue;
        }

        output.push(c);
    }

    output
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_generic_and_nested_refs() {
        let refs = type_refs(
            "System.Collections.Generic.IEnumerable<System.Collections.Generic.KeyValuePair<TKey,TValue>>",
        );
        assert!(refs.contains(&(
            "IEnumerable".into(),
            "System.Collections.Generic.IEnumerable`1".into()
        )));
        assert!(refs.contains(&(
            "KeyValuePair".into(),
            "System.Collections.Generic.KeyValuePair`2".into()
        )));
        let refs = type_refs("System.Collections.Generic.Dictionary<TKey,TValue>+KeyCollection");
        assert!(refs.contains(&(
            "KeyCollection".into(),
            "System.Collections.Generic.Dictionary`2.KeyCollection".into()
        )));
        let refs = type_refs("System.String[]");
        assert_eq!(refs, vec![("String".into(), "System.String".into())]);
        // A bare generic parameter is not a reference.
        assert_eq!(type_refs("T"), Vec::new());
    }

    #[test]
    fn splits_where_clauses_off_the_head() {
        let (head, clauses, semi) =
            split_where("public static T Max<T> (T a, T b) where T : class where T : new();");
        assert_eq!(head, "public static T Max<T> (T a, T b)");
        assert_eq!(clauses, vec!["where T : class", "where T : new()"]);
        assert!(semi);
        // Without a clause, the signature is returned as it is (minus the `;`).
        assert_eq!(
            split_where("public int Count { get; }"),
            ("public int Count { get; }", vec![], false)
        );
        // Arrows are not closing angle brackets, so the depth stays balanced.
        let (head, clauses, _) =
            split_where("public Func<int,int> F<T> (Func<T,int> f) where T : IFoo<Func<T,int>>;");
        assert_eq!(
            (head, clauses),
            (
                "public Func<int,int> F<T> (Func<T,int> f)",
                vec!["where T : IFoo<Func<T,int>>"]
            )
        );
    }

    #[test]
    fn where_clauses_go_at_the_bottom_like_rustdoc() {
        assert_eq!(
            pretty("public static bool Has<T> (T x) where T : class;"),
            "public static bool Has<T>(T x)\n    where T : class;"
        );
        assert_eq!(
            pretty("public class Pair<K,V> : IPair<K,V> where K : notnull where V : class"),
            "public class Pair<K,V> : IPair<K,V>\n    where K : notnull\n    where V : class"
        );
        // A `:` inside a constraint is not a base-type list, even when the head is long.
        let long = format!(
            "public static void Wrap<T> ({}) where T : IFoo",
            ["int a"; 30].join(", ")
        );
        let output = pretty(&long);
        assert!(
            output.starts_with("public static void Wrap<T>(\n    int a,\n"),
            "{output}"
        );
        assert!(output.ends_with("int a\n)\n    where T : IFoo"), "{output}");
        // A long base-type list wraps after the head (no trailing space), and the clause comes last.
        let bases = format!(
            "public interface IX<T> : {} where T : IX<T>",
            ["System.IFoo<T>"; 8].join(", ")
        );
        let output = pretty(&bases);
        assert!(
            output
                .starts_with("public interface IX<T>\n    : System.IFoo<T>,\n      System.IFoo<T>"),
            "{output}"
        );
        assert!(
            output.ends_with("System.IFoo<T>\n    where T : IX<T>"),
            "{output}"
        );
        assert!(
            output.lines().all(|line| line == line.trim_end()),
            "no trailing spaces: {output:?}"
        );
        // Signatures without constraints keep the plain layout.
        assert_eq!(
            pretty("public int Count { get; }"),
            "public int Count { get; }"
        );
        assert_eq!(pretty("public void Clear ();"), "public void Clear();");
    }
}

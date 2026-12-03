//! The search: how the index is read and how a query becomes a ranked list of results.
//!
//! Nothing in this file touches the browser, so it is tested with a plain `cargo test`.
//! The ranking follows the rules of the JavaScript it replaced exactly, including its habit of
//! measuring text in UTF-16 units, so the results come out in the same order.

use crate::json::{Invalid, Reader};
use std::fmt::Write as _;

/// A kind of item. The position in `KINDS` is the kind code used in the index; the site
/// generator writes the same list (`type_code` and `member_code` in `src/render.rs`).
pub struct Kind {
    /// The word that limits a search to this kind (`class:list`).
    pub filter: &'static str,
    /// The CSS class rustdoc uses to color the result.
    pub css_class: &'static str,
    /// The label shown before the name.
    pub label: &'static str,
}

const fn kind(filter: &'static str, css_class: &'static str, label: &'static str) -> Kind {
    Kind {
        filter,
        css_class,
        label,
    }
}

pub const KINDS: [Kind; 13] = [
    kind("namespace", "mod", "namespace"),
    kind("class", "struct", "class"),
    kind("struct", "struct", "struct"),
    kind("interface", "trait", "interface"),
    kind("enum", "enum", "enum"),
    kind("delegate", "type", "delegate"),
    kind("record", "struct", "record"),
    kind("ctor", "method", "constructor"),
    kind("method", "method", "method"),
    kind("property", "method", "property"),
    kind("field", "structfield", "field"),
    kind("event", "structfield", "event"),
    kind("operator", "method", "operator"),
];

const NAMESPACE_KIND: u8 = 0;
const MEMBER_FILTERS: [&str; 6] = ["ctor", "method", "property", "field", "event", "operator"];
const MAX_RESULTS: usize = 200;

/// A type or namespace: kind code, namespace number, name, page, summary.
struct TypeRow(u8, usize, String, String, String);

impl TypeRow {
    fn read(reader: &mut Reader) -> Result<Self, Invalid> {
        reader.expect(b'[')?;
        let kind_code = kind_code(reader)?;
        reader.comma()?;
        let namespace_index = reader.number()?;
        reader.comma()?;
        let name = reader.string()?;
        reader.comma()?;
        let url = reader.string()?;
        reader.comma()?;
        let description = reader.string()?;
        reader.expect(b']')?;

        Ok(TypeRow(kind_code, namespace_index, name, url, description))
    }
}

/// A member: kind code, number of its type, name, anchor on the type's page.
struct MemberRow(u8, usize, String, String);

impl MemberRow {
    fn read(reader: &mut Reader) -> Result<Self, Invalid> {
        reader.expect(b'[')?;
        let kind_code = kind_code(reader)?;
        reader.comma()?;
        let type_index = reader.number()?;
        reader.comma()?;
        let name = reader.string()?;
        reader.comma()?;
        let anchor = reader.string()?;
        reader.expect(b']')?;

        Ok(MemberRow(kind_code, type_index, name, anchor))
    }
}

fn kind_code(reader: &mut Reader) -> Result<u8, Invalid> {
    u8::try_from(reader.number()?).map_err(|_| Invalid)
}

/// The index as the site generator writes it (`search_index` in `src/render.rs`):
/// `{"ns": [...], "t": [...types], "m": [...members]}`.
struct RawIndex {
    namespaces: Vec<String>,
    types: Vec<TypeRow>,
    members: Vec<MemberRow>,
}

impl RawIndex {
    fn read(json: &str) -> Result<Self, Invalid> {
        let mut index = RawIndex {
            namespaces: Vec::new(),
            types: Vec::new(),
            members: Vec::new(),
        };
        let mut reader = Reader::new(json);

        reader.object(|key, reader| match key {
            "ns" => reader.array(|reader| {
                index.namespaces.push(reader.string()?);
                Ok(())
            }),
            "t" => reader.array(|reader| {
                index.types.push(TypeRow::read(reader)?);
                Ok(())
            }),
            "m" => reader.array(|reader| {
                index.members.push(MemberRow::read(reader)?);
                Ok(())
            }),
            _ => reader.skip_value(),
        })?;
        reader.finish()?;

        Ok(index)
    }
}

/// Lowercase text to search in, made once per type.
struct TypeKey {
    /// The last dotted part of the name.
    last: String,
    /// The namespace and name together.
    full: String,
}

/// The parsed index, with the lowercase search keys prepared.
pub struct Index {
    raw: RawIndex,
    type_keys: Vec<TypeKey>,
    member_keys: Vec<String>,
}

pub struct SearchResult {
    /// Lower comes first.
    rank: f64,
    pub kind: &'static Kind,
    /// The namespace (and type, for members) in front of the name.
    pub path: String,
    pub name: String,
    pub href: String,
    pub description: String,
}

impl Index {
    pub fn parse(json: &str) -> Result<Index, Invalid> {
        let raw = RawIndex::read(json)?;

        let type_keys = raw
            .types
            .iter()
            .map(|TypeRow(kind_code, namespace_index, name, ..)| {
                let plain = strip_generics(name).to_lowercase();
                let namespace = raw
                    .namespaces
                    .get(*namespace_index)
                    .map_or_else(String::new, |namespace| namespace.to_lowercase());

                TypeKey {
                    last: plain.rsplit('.').next().unwrap_or_default().to_string(),
                    full: if *kind_code == NAMESPACE_KIND {
                        plain
                    } else {
                        format!("{namespace}.{plain}")
                    },
                }
            })
            .collect();
        let member_keys = raw
            .members
            .iter()
            .map(|MemberRow(_, _, name, _)| name.to_lowercase())
            .collect();

        Ok(Index {
            raw,
            type_keys,
            member_keys,
        })
    }

    /// The best matches for what was typed, at most `MAX_RESULTS`. `root` is the path from the
    /// current page to the top of the site, put in front of every link.
    pub fn search(&self, raw_query: &str, root: &str) -> Vec<SearchResult> {
        let lowercase_query = raw_query.trim().to_lowercase();
        let (kind_filter, query) = split_kind_filter(&lowercase_query);
        let query = strip_generics(query)
            .split_whitespace()
            .collect::<String>()
            .replace("::", ".");

        if query.is_empty() {
            return Vec::new();
        }

        // `list.add` looks for `add` inside the types that match `list`.
        let last_dot = query.rfind('.');
        let path_prefix = match last_dot {
            Some(dot) if dot > 0 => &query[..dot],
            _ => "",
        };
        let name = match last_dot {
            Some(dot) if dot > 0 => &query[dot + 1..],
            _ => query.as_str(),
        };

        let mut results = self.type_results(kind_filter, &query, name, path_prefix, root);

        if kind_filter.is_none_or(|filter| MEMBER_FILTERS.contains(&filter)) {
            results.extend(self.member_results(kind_filter, name, path_prefix, root));
        }

        // A stable sort, so equal ranks keep the order of the index.
        results.sort_by(|left, right| left.rank.total_cmp(&right.rank));
        results.truncate(MAX_RESULTS);

        results
    }

    fn type_results(
        &self,
        kind_filter: Option<&str>,
        query: &str,
        name: &str,
        path_prefix: &str,
        root: &str,
    ) -> Vec<SearchResult> {
        let has_dot = query.contains('.');
        let mut results = Vec::new();

        for (row, key) in self.raw.types.iter().zip(&self.type_keys) {
            let TypeRow(kind_code, namespace_index, type_name, url, description) = row;
            let Some(kind) = KINDS.get(usize::from(*kind_code)) else {
                continue;
            };

            if kind_filter.is_some_and(|filter| kind.filter != filter) {
                continue;
            }

            let rank = if *kind_code == NAMESPACE_KIND {
                let rank = score(&key.full, query);

                if rank < 0.0 {
                    score(&key.last, query)
                } else {
                    rank
                }
            } else {
                if !path_prefix.is_empty() && !key.full.contains(path_prefix) {
                    continue;
                }

                let rank = score(&key.last, if name.is_empty() { &key.last } else { name });

                if rank < 0.0 && !has_dot && key.full.contains(query) {
                    3.0
                } else {
                    rank
                }
            };

            if rank < 0.0 {
                continue;
            }

            let namespace_path = if *kind_code == NAMESPACE_KIND {
                type_name
                    .rfind('.')
                    .map_or("", |dot| &type_name[..=dot])
                    .to_string()
            } else {
                format!("{}.", self.namespace(*namespace_index))
            };
            let shown_name = if *kind_code == NAMESPACE_KIND {
                type_name[namespace_path.len()..].to_string()
            } else {
                type_name.clone()
            };

            results.push(SearchResult {
                rank: rank + length_tiebreak(type_name),
                kind,
                path: namespace_path,
                name: shown_name,
                href: format!("{root}{url}"),
                description: description.clone(),
            });
        }

        results
    }

    fn member_results(
        &self,
        kind_filter: Option<&str>,
        name: &str,
        path_prefix: &str,
        root: &str,
    ) -> Vec<SearchResult> {
        let mut results = Vec::new();

        for (row, member_key) in self.raw.members.iter().zip(&self.member_keys) {
            let MemberRow(kind_code, type_index, member_name, anchor) = row;
            let Some(kind) = KINDS.get(usize::from(*kind_code)) else {
                continue;
            };

            if kind_filter.is_some_and(|filter| kind.filter != filter) {
                continue;
            }

            // Members match on exact or prefix only.
            let mut rank = score(member_key, name);

            if rank < 0.0 || rank > 1.5 {
                continue;
            }

            let (Some(owner_key), Some(owner_row)) = (
                self.type_keys.get(*type_index),
                self.raw.types.get(*type_index),
            ) else {
                continue;
            };
            let matches_prefix =
                owner_key.full.ends_with(path_prefix) || owner_key.last.contains(path_prefix);

            if !path_prefix.is_empty() && !matches_prefix {
                continue;
            }

            // `list.add`: put the members of the exact type `list` first.
            let is_exact_owner = owner_key.last == path_prefix
                || owner_key.full.ends_with(&format!(".{path_prefix}"));

            if !path_prefix.is_empty() && is_exact_owner {
                rank -= 0.4;
            }

            let TypeRow(_, owner_namespace_index, owner_name, owner_url, _) = owner_row;

            results.push(SearchResult {
                rank: rank + 0.5 + length_tiebreak(member_name),
                kind,
                path: format!("{}.{owner_name}.", self.namespace(*owner_namespace_index)),
                name: member_name.clone(),
                href: format!("{root}{owner_url}#{anchor}"),
                description: String::new(),
            });
        }

        results
    }

    fn namespace(&self, index: usize) -> &str {
        self.raw
            .namespaces
            .get(index)
            .map_or("undefined", String::as_str)
    }
}

/// The results as HTML: a list in rustdoc's markup, or a hint when there are none.
pub fn results_html(results: &[SearchResult]) -> String {
    if results.is_empty() {
        return concat!(
            "<div class=\"search-failed active\">No results :(<br/>Try a shorter query, ",
            "a dotted path like <code>list.add</code>, or a kind filter such as ",
            "<code>class:</code>.</div>"
        )
        .to_string();
    }

    let mut html = String::from("<ul class=\"search-results active\">");

    for result in results {
        let css_class = result.kind.css_class;

        let _ = write!(
            html,
            concat!(
                "<a class=\"result-{css}\" href=\"{href}\"><span class=\"result-name\">",
                "<span class=\"typename\">{label}</span><div class=\"path\">{path}",
                "<span class=\"{css}\">{name}</span></div></span>",
                "<div class=\"desc\">{description}</div></a>"
            ),
            css = css_class,
            href = escape_html(&result.href),
            label = result.kind.label,
            path = breakable(&result.path),
            name = breakable(&result.name),
            description = escape_html(&result.description),
        );
    }

    html.push_str("</ul>");

    html
}

/// The number shown next to "In Names": `200+` when the list was cut off.
pub fn count_label(results: &[SearchResult]) -> String {
    if results.len() >= MAX_RESULTS {
        format!("{MAX_RESULTS}+")
    } else {
        results.len().to_string()
    }
}

/// `class:list` -> (`Some("class")`, `list`). A word that is not a kind is not a filter.
fn split_kind_filter(query: &str) -> (Option<&str>, &str) {
    let word_end = query
        .find(|ch: char| !ch.is_ascii_lowercase())
        .unwrap_or(query.len());

    if word_end == 0 || !query[word_end..].starts_with(':') {
        return (None, query);
    }

    let word = &query[..word_end];
    let rest = query[word_end + 1..].trim_start();
    // A pattern that cannot cross a line break, as before.
    let single_line = !rest.contains(['\n', '\r', '\u{2028}', '\u{2029}']);

    if single_line && KINDS.iter().any(|kind| kind.filter == word) {
        (Some(word), rest)
    } else {
        (None, query)
    }
}

/// `List<Dictionary<K,V>>` -> `List`: repeat until no generic arguments are left.
fn strip_generics(text: &str) -> String {
    let mut text = text.to_string();

    loop {
        let stripped = strip_innermost_brackets(&text);

        if stripped == text {
            return stripped;
        }

        text = stripped;
    }
}

/// Remove every `<...>` that has no `<` or `>` inside it. A `<` that is not closed by a `>`
/// before the next `<` stays as text.
fn strip_innermost_brackets(text: &str) -> String {
    let mut output = String::with_capacity(text.len());
    let mut rest = text;

    while let Some(open) = rest.find('<') {
        let after = &rest[open + 1..];

        match after.find(['<', '>']) {
            Some(position) if after.as_bytes()[position] == b'>' => {
                output.push_str(&rest[..open]);
                rest = &after[position + 1..];
            }
            _ => {
                output.push_str(&rest[..=open]);
                rest = after;
            }
        }
    }

    output.push_str(rest);

    output
}

/// Lower is better: 0 exact, 1 prefix, 2 and up for a match further in (earlier is better),
/// -1 for no match.
fn score(name: &str, query: &str) -> f64 {
    if name == query {
        return 0.0;
    }

    if name.starts_with(query) {
        return 1.0;
    }

    match name.find(query) {
        Some(byte_position) if byte_position > 0 => {
            let position = utf16_len(&name[..byte_position]).min(20);

            2.0 + f64::from(u8::try_from(position).unwrap_or(20)) / 100.0
        }
        _ => -1.0,
    }
}

/// What JavaScript calls `length`.
fn utf16_len(text: &str) -> usize {
    text.encode_utf16().count()
}

/// A thousandth of the name's length, added to a rank so that shorter names win a tie.
fn length_tiebreak(text: &str) -> f64 {
    f64::from(u32::try_from(utf16_len(text)).unwrap_or(u32::MAX)) / 1000.0
}

fn escape_html(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());

    for ch in text.chars() {
        match ch {
            '&' => escaped.push_str("&amp;"),
            '<' => escaped.push_str("&lt;"),
            '>' => escaped.push_str("&gt;"),
            '"' => escaped.push_str("&quot;"),
            _ => escaped.push(ch),
        }
    }

    escaped
}

/// Escaped, with a break opportunity after every dot and comma, so long paths wrap at those
/// points instead of in the middle of a word.
fn breakable(text: &str) -> String {
    escape_html(text)
        .replace('.', ".<wbr>")
        .replace(',', ",<wbr>")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A small index: namespaces `System` and `System.Collections`, four types, three members.
    const INDEX: &str = r#"{
        "ns": ["System", "System.Collections"],
        "t": [
            [0, 0, "System", "System/index.html", "Core types."],
            [0, 1, "System.Collections", "System/Collections/index.html", ""],
            [1, 1, "List<T>", "System/Collections/class.List-1.html", "A list <of> things."],
            [3, 1, "IList", "System/Collections/interface.IList.html", ""],
            [1, 0, "String", "System/class.String.html", "Text."]
        ],
        "m": [
            [8, 2, "Add", "method.Add"],
            [8, 3, "Add", "method.Add"],
            [9, 4, "Length", "property.Length"]
        ]
    }"#;

    fn index() -> Index {
        Index::parse(INDEX).unwrap()
    }

    fn names(results: &[SearchResult]) -> Vec<String> {
        results
            .iter()
            .map(|result| format!("{}{}", result.path, result.name))
            .collect()
    }

    #[test]
    fn exact_match_comes_first_and_generics_are_ignored() {
        let results = index().search("List<int>", "../");

        assert_eq!(
            names(&results),
            ["System.Collections.List<T>", "System.Collections.IList"]
        );
        assert_eq!(results[0].href, "../System/Collections/class.List-1.html");
    }

    #[test]
    fn a_dotted_path_searches_members_of_the_matching_type() {
        let results = index().search("list.add", "");

        // The class `List` ranks above the interface `IList`, which only contains "list".
        assert_eq!(
            names(&results),
            [
                "System.Collections.List<T>.Add",
                "System.Collections.IList.Add"
            ]
        );
        assert_eq!(
            results[0].href,
            "System/Collections/class.List-1.html#method.Add"
        );
    }

    #[test]
    fn a_kind_filter_limits_the_search() {
        let index = index();

        assert_eq!(names(&index.search("class:str", "")), ["System.String"]);
        assert_eq!(names(&index.search("namespace: system", ""))[0], "System");
        assert_eq!(index.search("property:len", "").len(), 1);
        // A word that is not a kind is searched for as text.
        assert!(index.search("nothing:list", "").is_empty());
    }

    #[test]
    fn namespaces_show_their_parent_as_the_path() {
        let results = index().search("collections", "");

        assert_eq!(results[0].path, "System.");
        assert_eq!(results[0].name, "Collections");
    }

    #[test]
    fn an_empty_or_unmatched_query_has_no_results() {
        let index = index();

        assert!(index.search("   ", "").is_empty());
        assert!(index.search("<int>", "").is_empty());
        assert!(index.search("zzzz", "").is_empty());
    }

    #[test]
    fn results_are_capped_and_counted() {
        let rows: Vec<String> = (0..250)
            .map(|number| format!("[1, 0, \"Item{number}\", \"item{number}.html\", \"\"]"))
            .collect();
        let json = format!(
            "{{\"ns\": [\"System\"], \"t\": [{}], \"m\": []}}",
            rows.join(",")
        );
        let results = Index::parse(&json).unwrap().search("item", "");

        assert_eq!(results.len(), 200);
        assert_eq!(count_label(&results), "200+");
        assert_eq!(count_label(&results[..3]), "3");
    }

    #[test]
    fn score_orders_exact_prefix_and_inner_matches() {
        assert_eq!(score("list", "list"), 0.0);
        assert_eq!(score("listing", "list"), 1.0);
        assert_eq!(score("ilist", "list"), 2.01);
        assert_eq!(score("abc", "xyz"), -1.0);
    }

    #[test]
    fn generics_are_stripped_at_every_depth() {
        assert_eq!(strip_generics("List<Dictionary<K,V>>"), "List");
        assert_eq!(strip_generics("a<b>c<d>"), "ac");
        assert_eq!(strip_generics("a<b"), "a<b");
        assert_eq!(strip_generics("a<b<c>d>"), "a");
        assert_eq!(strip_generics("1 < 2 > 1"), "1  1");
    }

    #[test]
    fn html_is_escaped_and_paths_can_wrap() {
        let results = index().search("list", "");
        let html = results_html(&results);

        assert!(html.contains("List&lt;T&gt;"));
        assert!(html.contains("System.<wbr>Collections.<wbr>"));
        assert!(html.contains("<div class=\"desc\">A list &lt;of&gt; things.</div>"));
        assert!(results_html(&[]).contains("No results :("));
    }
}

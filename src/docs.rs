//! Turns ECMA `<Docs>` content into HTML.
//!
//! Two dialects meet here: XML doc tags (`<see cref>`, `<paramref>`, `<list>`, …)
//! and `DocFX` markdown inside `<format type="text/markdown"><![CDATA[…]]>` with
//! `<xref:uid>` links, `:::code` snippet directives and `> [!NOTE]` alerts.

use crate::highlight::{self, escape};
use crate::model::{self, Model};
use pulldown_cmark::{CodeBlockKind, Event, HeadingLevel, Options, Parser, Tag, TagEnd};
use roxmltree::Node;
use std::fmt::Write as _;
use std::path::Path;

pub struct DocContext<'a> {
    pub model: &'a Model,
    /// Relative prefix from the current page to the output root, e.g. `../../`.
    pub root: &'a str,
    /// `dotnet-api-docs` checkout root (for `~/snippets/...`).
    pub repo: &'a Path,
    /// Added to markdown heading levels (member docs use smaller headings).
    pub heading_shift: u8,
}

#[derive(Default)]
pub struct Docs {
    pub summary: String,
    pub remarks: String,
    pub example: String,
    pub returns: String,
    pub value: String,
    pub params: Vec<(String, String)>,
    pub type_params: Vec<(String, String)>,
    pub exceptions: Vec<(String, String)>,
    pub see_also: Vec<String>,
}

fn is_placeholder(html: &str) -> bool {
    let trimmed = html.trim();
    trimmed.is_empty() || trimmed == "To be added." || trimmed == "<p>To be added.</p>"
}

pub fn parse_docs(source: &str, context: &DocContext) -> Docs {
    let mut parsed = Docs::default();

    if source.is_empty() {
        return parsed;
    }

    let Ok(document) = roxmltree::Document::parse(source) else {
        return parsed;
    };

    for node in document
        .root_element()
        .children()
        .filter(roxmltree::Node::is_element)
    {
        let html = || {
            let rendered = children_html(node, context);

            if is_placeholder(&rendered) {
                String::new()
            } else {
                rendered
            }
        };

        match node.tag_name().name() {
            "summary" => parsed.summary = html(),
            "remarks" => parsed.remarks = html(),
            "example" => parsed.example = html(),
            "returns" => parsed.returns = html(),
            "value" => parsed.value = html(),
            "param" => parsed.params.push((
                node.attribute("name").unwrap_or_default().to_string(),
                html(),
            )),
            "typeparam" => parsed.type_params.push((
                node.attribute("name").unwrap_or_default().to_string(),
                html(),
            )),
            "exception" => {
                let cref = node.attribute("cref").unwrap_or_default();
                parsed
                    .exceptions
                    .push((link_html(cref, None, false, context), html()));
            }
            "altmember" | "seealso" => {
                if let Some(cref) = node.attribute("cref") {
                    parsed.see_also.push(link_html(cref, None, true, context));
                }
            }
            _ => {}
        }
    }

    parsed
}

/// Render only a `<summary>…</summary>` source fragment (used on listing pages).
pub fn summary_html(source: &str, context: &DocContext) -> String {
    if source.is_empty() {
        return String::new();
    }

    match roxmltree::Document::parse(source) {
        Ok(document) => {
            let rendered = children_html(document.root_element(), context);

            if is_placeholder(&rendered) {
                String::new()
            } else {
                rendered
            }
        }
        Err(_) => String::new(),
    }
}

/// First sentence of an HTML summary, for one-line descriptions.
pub fn first_sentence_text(html: &str) -> String {
    let text = strip_tags(html);
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");

    match text.find(". ") {
        Some(sentence_end) if sentence_end < 300 => text[..=sentence_end].to_string(),
        _ if text.chars().count() > 300 => text.chars().take(297).collect::<String>() + "…",
        _ => text,
    }
}

pub fn strip_tags(html: &str) -> String {
    let mut output = String::with_capacity(html.len());
    let mut in_tag = false;

    for ch in html.chars() {
        match ch {
            '<' => in_tag = true,
            '>' => in_tag = false,
            _ if !in_tag => output.push(ch),
            _ => {}
        }
    }
    output
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&amp;", "&")
}

/// Link to a cref / uid. Unknown targets go to learn.microsoft.com.
pub fn link_html(
    cref: &str,
    text: Option<&str>,
    name_with_type: bool,
    context: &DocContext,
) -> String {
    if cref.is_empty() {
        return text.map_or_default(escape);
    }

    let (href, class, display) = match context.model.resolve(cref) {
        Some(target) => {
            let display = if name_with_type {
                &target.qualified
            } else {
                &target.short
            };
            (
                format!("{}{}", context.root, target.url),
                target.class,
                display.clone(),
            )
        }
        None => (
            model::learn_url(cref),
            "external",
            fallback_display(cref, name_with_type),
        ),
    };
    let display = text.map_or(display, str::to_string);
    format!(
        "<a href=\"{}\" class=\"{class}\"><code>{}</code></a>",
        escape(&href),
        escape(&display)
    )
}

/// `M:System.Text.StringBuilder.Append(System.Char)` -> `Append` / `StringBuilder.Append`.
pub fn fallback_display(cref: &str, name_with_type: bool) -> String {
    let key = model::normalize_xref(cref);
    let key = key.trim_end_matches('*');
    let key = key.split('(').next().unwrap_or(key);
    let parts: Vec<&str> = key.split('.').collect();
    let clean = |segment: &str| {
        let segment = segment.split('`').next().unwrap_or(segment);
        segment.replace("#ctor", "")
    };
    let last = parts.last().map_or_default(|segment| clean(segment));

    if name_with_type && parts.len() >= 2 {
        format!("{}.{}", clean(parts[parts.len() - 2]), last)
    } else if last.is_empty() && parts.len() >= 2 {
        clean(parts[parts.len() - 2])
    } else {
        last
    }
}

/// `<see langword="true" />`: learn.microsoft.com shows a language keyword as plain code.
fn langword_html(word: &str) -> String {
    format!("<code>{}</code>", escape(word))
}

/// Markdown block syntax found in plain (non-`format`) XML doc text.
fn has_block_markdown(text: &str) -> bool {
    text.contains("```")
        || text.contains(":::")
        || text.contains("|---")
        || text.contains("| ---")
        || text.lines().any(|line| {
            let trimmed = line.trim_start();
            trimmed.starts_with("## ")
                || trimmed.starts_with("# ")
                || trimmed.starts_with("### ")
                || trimmed.starts_with("> [!")
        })
}

/// Inline markdown found in plain XML doc text: `**bold**`, `` `code` ``, `[text](url)`, includes.
fn has_inline_markdown(text: &str) -> bool {
    text.contains("**")
        || text.contains('`')
        || text.contains("](")
        || text.contains("[!")
        || text.contains("<xref:")
}

/// HTML for a text node of an XML doc element.
///
/// Microsoft's XML sometimes holds markdown outside `<format type="text/markdown">`:
/// whole remarks with `## Remarks` headings and fences, or inline `**bold**` and
/// `` `code` ``. Those are rendered as markdown; everything else is escaped text.
fn text_html(text: &str, context: &DocContext) -> String {
    if has_block_markdown(text) {
        return markdown(text, context);
    }

    if !has_inline_markdown(text) {
        return escape(text);
    }

    // Inline only: collapse whitespace (XML indentation must not become a code block),
    // keep one leading/trailing space so the text still joins its neighbours.
    let lead = if text.starts_with(char::is_whitespace) {
        " "
    } else {
        ""
    };
    let trail = if text.ends_with(char::is_whitespace) {
        " "
    } else {
        ""
    };
    let collapsed = text.split_whitespace().collect::<Vec<_>>().join(" ");
    // Escape HTML in the prose (so `List<T>` stays text), then let markdown do the rest.
    let source = strip_inline_includes(&rewrite_xrefs(&escape_md_text(&collapsed), context));
    let html = render_markdown(&source, 0);
    let trimmed = html.trim();
    let inner = trimmed
        .strip_prefix("<p>")
        .and_then(|rest| rest.strip_suffix("</p>"))
        .unwrap_or(trimmed);

    format!("{lead}{inner}{trail}")
}

/// Escape `&`, `<`, `>` in prose for markdown, except `<xref:…>` tokens (rewritten later).
fn escape_md_text(text: &str) -> String {
    let mut output = String::with_capacity(text.len() + 16);
    let mut rest = text;

    while let Some(start) = rest.find("<xref:") {
        output.push_str(&escape_text_only(&rest[..start]));
        let after = &rest[start..];
        let end = after.find('>').map_or(after.len(), |tag_end| tag_end + 1);
        output.push_str(&after[..end]);
        rest = &after[end..];
    }

    output.push_str(&escape_text_only(rest));

    output
}

fn escape_text_only(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

fn children_html(node: Node, context: &DocContext) -> String {
    let mut output = String::new();

    for child in node.children() {
        node_html(child, context, &mut output);
    }

    output
}

fn node_html(node: Node, context: &DocContext, output: &mut String) {
    if node.is_text() {
        output.push_str(&text_html(node.text().unwrap_or_default(), context));

        return;
    }

    if !node.is_element() {
        return;
    }

    match node.tag_name().name() {
        "see" | "seealso" => {
            if let Some(cref) = node.attribute("cref") {
                let text = node
                    .text()
                    .map(str::trim)
                    .filter(|trimmed| !trimmed.is_empty());
                output.push_str(&link_html(cref, text, false, context));
            } else if let Some(word) = node.attribute("langword") {
                output.push_str(&langword_html(word));
            } else if let Some(href) = node.attribute("href").map(str::trim) {
                let text = node
                    .text()
                    .map(str::trim)
                    .filter(|trimmed| !trimmed.is_empty());

                if let Some(uid) = href.strip_prefix("xref:") {
                    output.push_str(&link_html(uid, text, false, context));

                    return;
                }

                let inner = children_html(node, context);
                let inner = if inner.trim().is_empty() {
                    escape(href)
                } else {
                    inner
                };
                let _ = write!(
                    output,
                    "<a href=\"{}\">{inner}</a>",
                    escape(&absolute_learn(href))
                );
            }
        }
        "paramref" | "typeparamref" => {
            let _ = write!(
                output,
                "<code>{}</code>",
                escape(node.attribute("name").unwrap_or_default())
            );
        }
        "c" => {
            let _ = write!(output, "<code>{}</code>", children_html(node, context));
        }
        "code" => {
            let text = node.text().unwrap_or_default();
            output.push_str(&code_block(&highlight::csharp_plain(&dedent(text)), ""));
        }

        // A <para> may contain <code> or <list>: never nest those blocks inside <p>.
        "para" | "p" => output.push_str(&paragraphs(&children_html(node, context))),
        "b" | "strong" => {
            let _ = write!(output, "<strong>{}</strong>", children_html(node, context));
        }
        "i" | "em" => {
            let _ = write!(output, "<em>{}</em>", children_html(node, context));
        }
        "br" => output.push_str("<br>"),
        "a" => {
            let href = node.attribute("href").unwrap_or("#");
            let _ = write!(
                output,
                "<a href=\"{}\">{}</a>",
                escape(&absolute_learn(href)),
                children_html(node, context)
            );
        }
        "list" => list_html(node, context, output),
        "format" => {
            if node.attribute("type") == Some("text/markdown") {
                output.push_str(&markdown(node.text().unwrap_or_default(), context));
            } else {
                output.push_str(&children_html(node, context));
            }
        }
        _ => output.push_str(&children_html(node, context)),
    }
}

fn list_html(node: Node, context: &DocContext, output: &mut String) {
    let kind = node.attribute("type").unwrap_or("bullet");
    let part = |item: Node, tag: &str| {
        item.children()
            .find(|child| child.has_tag_name(tag))
            .map(|child| children_html(child, context))
    };

    if kind == "table" {
        output.push_str("<table>");

        for item in node.children().filter(roxmltree::Node::is_element) {
            let cell = if item.has_tag_name("listheader") {
                "th"
            } else {
                "td"
            };
            let term = part(item, "term").unwrap_or_default();
            let desc = part(item, "description").unwrap_or_default();
            let _ = write!(
                output,
                "<tr><{cell}>{term}</{cell}><{cell}>{desc}</{cell}></tr>"
            );
        }

        output.push_str("</table>");

        return;
    }

    let tag = if kind == "number" { "ol" } else { "ul" };
    let _ = write!(output, "<{tag}>");

    for item in node.children().filter(|child| child.has_tag_name("item")) {
        let term = part(item, "term");
        let desc = part(item, "description");
        output.push_str("<li>");

        match (term, desc) {
            (Some(term), Some(description)) => {
                let _ = write!(output, "<strong>{term}</strong> — {description}");
            }
            (Some(term), None) => output.push_str(&term),
            (None, Some(description)) => output.push_str(&description),
            (None, None) => output.push_str(&children_html(item, context)),
        }

        output.push_str("</li>");
    }

    let _ = write!(output, "</{tag}>");
}

fn absolute_learn(href: &str) -> String {
    if let Some(rest) = href.strip_prefix("~/") {
        format!("{REPO_BLOB}{rest}")
    } else if let Some(rest) = href.strip_prefix('/') {
        format!("{LEARN}{rest}")
    } else {
        href.to_string()
    }
}

/// Expand tabs to the next multiple of 4 columns.
fn expand_tabs(text: &str) -> String {
    if !text.contains('\t') {
        return text.to_string();
    }

    let mut output = String::with_capacity(text.len() + 32);
    let mut column = 0;

    for ch in text.chars() {
        match ch {
            '\t' => {
                let spaces = 4 - column % 4;
                output.extend(std::iter::repeat_n(' ', spaces));
                column += spaces;
            }
            '\n' => {
                output.push(ch);
                column = 0;
            }
            _ => {
                output.push(ch);
                column += 1;
            }
        }
    }

    output
}

/// Remove common leading indentation and blank edge lines. Tabs are expanded to
/// 4 spaces first, so mixed tab/space indentation stays aligned.
pub fn dedent(text: &str) -> String {
    let expanded = expand_tabs(text);
    let lines: Vec<&str> = expanded.lines().map(str::trim_end).collect();
    let start = lines
        .iter()
        .position(|line| !line.trim().is_empty())
        .unwrap_or(0);
    let end = lines
        .iter()
        .rposition(|line| !line.trim().is_empty())
        .map_or(0, |offset| offset + 1);
    let lines = &lines[start..end.max(start)];
    let indent = lines
        .iter()
        .filter(|line| !line.trim().is_empty())
        .map(|line| line.len() - line.trim_start().len())
        .min()
        .unwrap_or(0);
    lines
        .iter()
        .map(|line| {
            if line.len() >= indent {
                &line[indent..]
            } else {
                line.trim_start()
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

// ---------------------------------------------------------------------------
// Paragraphs
// ---------------------------------------------------------------------------

const BLOCK_ELEMENTS: [&str; 15] = [
    "p",
    "div",
    "pre",
    "table",
    "ul",
    "ol",
    "dl",
    "blockquote",
    "details",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
];

/// Name of the block element that `text` starts with, if any.
fn block_start(text: &str) -> Option<&'static str> {
    let rest = text.strip_prefix('<')?;
    BLOCK_ELEMENTS.iter().copied().find(|name| {
        rest.strip_prefix(name)
            .and_then(|remainder| remainder.chars().next())
            .is_some_and(|ch| ch == '>' || ch == ' ' || ch == '/')
    })
}

/// End index (exclusive) of the element `name` that starts at `start`, counting nested elements.
fn element_end(html: &str, start: usize, name: &str) -> usize {
    let open = format!("<{name}");
    let close = format!("</{name}>");
    let mut depth = 0;
    let mut position = start;

    while position < html.len() {
        let rest = &html[position..];

        if rest.starts_with(&close) {
            depth -= 1;
            position += close.len();

            if depth == 0 {
                return position;
            }
            continue;
        }

        if rest.starts_with(&open) && block_start(rest) == Some(name) {
            depth += 1;
        }
        position += rest.chars().next().map_or(1, char::len_utf8);
    }

    html.len()
}

/// Wrap runs of inline HTML in `<p>` while passing block elements through untouched.
/// A block inside `<p>` is invalid HTML: browsers close the paragraph early and the
/// layout breaks (lists, code blocks and tables jump out of their context).
pub fn paragraphs(html: &str) -> String {
    let mut output = String::with_capacity(html.len() + 16);
    let mut inline = String::new();
    let flush = |inline: &mut String, output: &mut String| {
        let trimmed = inline.trim();

        if !trimmed.is_empty() {
            output.push_str("<p>");
            output.push_str(trimmed);
            output.push_str("</p>");
        }

        inline.clear();
    };
    let mut index = 0;

    while index < html.len() {
        let rest = &html[index..];

        if let Some(name) = block_start(rest) {
            flush(&mut inline, &mut output);
            let end = element_end(html, index, name);
            output.push_str(&html[index..end]);
            index = end;
            continue;
        }

        let ch = rest.chars().next().unwrap();
        inline.push(ch);
        index += ch.len_utf8();
    }

    flush(&mut inline, &mut output);

    output
}

// ---------------------------------------------------------------------------
// Markdown
// ---------------------------------------------------------------------------

fn attr<'tag>(directive: &'tag str, name: &str) -> Option<&'tag str> {
    let pattern = format!("{name}=\"");
    let start = directive.find(&pattern)? + pattern.len();
    let end = directive[start..].find('"')? + start;

    Some(&directive[start..end])
}

/// Load a snippet file region: `id="snippet1"` matches `// <snippet1>` … `// </snippet1>`.
pub fn load_snippet(repo: &Path, source: &str, snippet_id: Option<&str>) -> Option<String> {
    let relative_path = source.trim_start_matches("~/").trim_start_matches('/');
    let text = std::fs::read_to_string(repo.join(relative_path)).ok()?;
    let text = text.trim_start_matches('\u{feff}');

    let Some(snippet_id) = snippet_id else {
        return Some(dedent(text));
    };
    let lowercase_id = snippet_id.to_lowercase();
    let open = format!("<{lowercase_id}>");
    let close = format!("</{lowercase_id}>");
    let mut collecting = false;
    let mut found = false;
    let mut kept_lines = Vec::new();

    for line in text.lines() {
        let lowered = line.to_lowercase();
        let is_marker = lowered.trim_start().starts_with("//")
            || lowered.trim_start().starts_with("/*")
            || lowered.trim_start().starts_with("#region");

        if is_marker && lowered.contains(&close) {
            collecting = false;
            continue;
        }

        if is_marker && lowered.contains(&open) {
            collecting = true;
            found = true;
            continue;
        }

        if collecting {
            // Remove the markers of other snippets nested inside this one.
            let trimmed = lowered.trim_start();

            if trimmed.starts_with("//")
                && (trimmed.contains("<snippet") || trimmed.contains("</snippet"))
            {
                continue;
            }

            kept_lines.push(line);
        }
    }

    if found {
        Some(dedent(&kept_lines.join("\n")))
    } else {
        None
    }
}

fn learn_snippet_url(source: &str) -> String {
    let relative_path = source.trim_start_matches("~/");
    format!("https://github.com/dotnet/dotnet-api-docs/blob/main/{relative_path}")
}

/// Rewrite DocFX-specific syntax into `CommonMark` + inline HTML.
fn preprocess_markdown(markdown: &str, context: &DocContext) -> String {
    let mut output = String::with_capacity(markdown.len() + 64);
    // A CDATA block is often indented as a whole, which would turn every line into an
    // indented code block. Remove the shared indentation first.
    let markdown = dedent(markdown);
    let mut in_fence = false;

    for line in markdown.lines() {
        let trimmed = line.trim();
        // Fenced code is passed through unchanged (no xref or alert rewriting inside code).
        if trimmed.starts_with("```") {
            in_fence = !in_fence;
            output.push_str(trimmed);
            output.push('\n');
            continue;
        }

        if in_fence {
            output.push_str(line);
            output.push('\n');
            continue;
        }

        // Snippets keep the directive's indentation so a snippet inside a list item stays
        // inside that item (an unindented fence would end the list and turn the following
        // indented paragraphs into code blocks).
        let indent = &line[..line.len() - line.trim_start().len()];
        let push_fenced = |output: &mut String, code: &str| {
            output.push('\n');
            output.push_str(indent);
            output.push_str("```csharp\n");

            for code_line in code.lines() {
                if !code_line.is_empty() {
                    output.push_str(indent);
                }

                output.push_str(code_line);
                output.push('\n');
            }

            output.push_str(indent);
            output.push_str("```\n");
        };
        // :::code language="csharp" source="~/snippets/..." id="Snippet1":::
        if trimmed.starts_with(":::code") {
            if attr(trimmed, "language") == Some("csharp")
                && let Some(source) = attr(trimmed, "source")
            {
                match load_snippet(context.repo, source, attr(trimmed, "id")) {
                    Some(code) => push_fenced(&mut output, &code),
                    None => {
                        let _ = write!(
                            output,
                            "\n{indent}<a href=\"{}\">View C# example source</a>\n",
                            learn_snippet_url(source)
                        );
                    }
                }
            }
            continue;
        }

        // DocFX layout directives (`:::row:::`, `:::column:::`, `:::image …:::`) have no equivalent.
        if trimmed.starts_with(":::") {
            continue;
        }

        // Legacy: [!code-csharp[Name#1](~/snippets/csharp/...cs#Snippet1)]
        if let Some(rest) = trimmed.strip_prefix("[!code-") {
            if (rest.starts_with("csharp[") || rest.starts_with("cs["))
                && let (Some(bracket_open), Some(paren_close)) =
                    (trimmed.find("]("), trimmed.rfind(')'))
            {
                let target = &trimmed[bracket_open + 2..paren_close];
                let (path, id) = match target.split_once('#') {
                    Some((file, snippet)) => (file, Some(snippet)),
                    None => (target, None),
                };

                if let Some(code) = load_snippet(context.repo, path, id) {
                    push_fenced(&mut output, &code);
                }
            }
            continue;
        }

        if trimmed.starts_with("[!INCLUDE") || trimmed.starts_with("> [!INCLUDE") {
            continue;
        }

        // `<a name="x"></a>` link targets alone on a line would become empty paragraphs;
        // an empty `<div id>` is an HTML block in CommonMark and keeps the target.
        if let Some(name) = trimmed
            .strip_prefix("<a name=\"")
            .and_then(|after_prefix| after_prefix.split_once("\"></a>"))
            .filter(|(_, rest)| rest.trim().is_empty())
            .map(|(anchor_name, _)| anchor_name)
        {
            // The blank line ends the HTML block; otherwise a `## Heading` right below
            // would be swallowed into it as raw text.
            let _ = write!(output, "<div id=\"{}\"></div>\n\n", escape(name));
            continue;
        }

        // > [!NOTE] -> > **Note**
        let mut line = fix_dangling_link(&xml_doc_tags_to_html(
            &strip_stray_doc_tags(&strip_inline_includes(line)),
            context,
        ));

        for (marker, label) in [
            ("[!NOTE]", "Note"),
            ("[!TIP]", "Tip"),
            ("[!IMPORTANT]", "Important"),
            ("[!WARNING]", "Warning"),
            ("[!CAUTION]", "Caution"),
        ] {
            if line.contains(marker) {
                line = line.replace(marker, &format!("**{label}**"));
            }
        }

        output.push_str(&rewrite_xrefs(&line, context));
        output.push('\n');
    }

    output
}

/// Structural XML doc tags that sometimes leak into markdown text (e.g. a literal
/// `</remarks>` inside a CDATA block); as raw HTML they would close random elements.
fn strip_stray_doc_tags(line: &str) -> String {
    let mut cleaned = line.to_string();

    for tag in [
        "remarks", "summary", "returns", "value", "example", "para", "format",
    ] {
        for tag_text in [format!("<{tag}>"), format!("</{tag}>")] {
            if cleaned.contains(&tag_text) {
                cleaned = cleaned.replace(&tag_text, if tag == "para" { "\n\n" } else { "" });
            }
        }
    }

    cleaned
}

/// XML doc tags written inside markdown (`<see cref="…"/>`, `<see langword="…"/>`,
/// `<paramref name="…"/>`, `<c>…</c>`) become the same HTML as in XML docs.
/// Left as they are, markdown passes them through as unknown tags (invisible text), and a
/// backtick in a cref (``List`1``) would even start a code span.
fn xml_doc_tags_to_html(line: &str, context: &DocContext) -> String {
    if !line.contains('<') {
        return line.to_string();
    }

    let mut output = String::with_capacity(line.len());
    let mut rest = line;

    loop {
        let next = ["<see ", "<seealso ", "<paramref ", "<typeparamref ", "<c>"]
            .iter()
            .filter_map(|candidate| {
                rest.find(candidate)
                    .map(|tag_start| (tag_start, *candidate))
            })
            .min();
        let Some((tag_start, prefix)) = next else {
            break;
        };
        output.push_str(&rest[..tag_start]);
        let tail = &rest[tag_start..];

        if prefix == "<c>" {
            if let Some(close_start) = tail.find("</c>") {
                let _ = write!(output, "<code>{}</code>", &tail[3..close_start]);
                rest = &tail[close_start + 4..];
            } else {
                output.push_str("&lt;c&gt;");
                rest = &tail[3..];
            }
            continue;
        }

        let Some(tag_end) = tail.find('>') else {
            output.push_str(tail);
            rest = "";
            break;
        };
        let tag = &tail[..=tag_end];
        let self_closing = tag.ends_with("/>");
        let tag_name = prefix.trim_start_matches('<').trim();
        // `<see cref="X">text</see>` carries its own link text.
        let (inner, after) = if self_closing {
            (None, &tail[tag_end + 1..])
        } else {
            let close = format!("</{tag_name}>");

            match tail[tag_end + 1..].find(&close) {
                Some(inner_end) => (
                    Some(tail[tag_end + 1..tag_end + 1 + inner_end].trim()),
                    &tail[tag_end + 1 + inner_end + close.len()..],
                ),
                None => (None, &tail[tag_end + 1..]),
            }
        };
        // Tolerate a missing closing quote: `<see cref="T:Foo`1>`.
        let cref = attr(tag, "cref").or_else(|| {
            tag.find("cref=\"").map(|tag_start| {
                tag[tag_start + 6..].trim_end_matches(|ch: char| {
                    matches!(ch, '>' | '/' | '"') || ch.is_whitespace()
                })
            })
        });
        let html = if let Some(cref) = cref {
            link_html(cref, inner.filter(|text| !text.is_empty()), false, context)
        } else if let Some(word) = attr(tag, "langword") {
            langword_html(word)
        } else if let Some(name) = attr(tag, "name") {
            format!("<code>{}</code>", escape(name))
        } else if let Some(href) = attr(tag, "href") {
            format!(
                "<a href=\"{}\">{}</a>",
                escape(&absolute_learn(href)),
                escape(inner.unwrap_or(href))
            )
        } else {
            escape(tag)
        };
        output.push_str(&html);
        rest = after;
    }

    output.push_str(rest);

    output
}

/// A link like `… Standard](https://…)` is missing its opening `[` (a typo in the source),
/// so it would show as raw text. Turn the loose target into a visible link instead.
fn fix_dangling_link(line: &str) -> String {
    let mut output = line.to_string();
    let mut from = 0;

    while let Some(offset) = output[from..].find("](http") {
        let target_start = from + offset;
        let opened = output[..target_start].matches('[').count();
        let closed = output[..target_start].matches(']').count();

        let Some(end) = output[target_start..]
            .find(')')
            .map(|paren_offset| target_start + paren_offset)
        else {
            break;
        };

        if opened <= closed {
            let url = output[target_start + 2..end].to_string();
            let replacement = format!(" ([source]({url}))");
            output.replace_range(target_start..=end, &replacement);
            from = target_start + replacement.len();
        } else {
            from = end;
        }
    }

    output
}

/// Remove `[!INCLUDE[name](~/includes/file.md)]` tokens embedded in a line.
fn strip_inline_includes(line: &str) -> String {
    let mut text = line.to_string();

    while let Some(start) = text.find("[!INCLUDE") {
        // The token ends at the first `)]` after it.
        match text[start..].find(")]") {
            Some(end_offset) => text.replace_range(start..start + end_offset + 2, ""),
            None => break,
        }
    }

    text
}

/// `<xref:uid>` -> inline link; `](xref:uid)` -> `](url)`; `](/dotnet/…)` -> absolute learn URL.
fn rewrite_xrefs(line: &str, context: &DocContext) -> String {
    // Tolerate `[text](<xref:uid>)` and the malformed `[text](<xref:uid)`.
    let line = line.replace("](<xref:", "](xref:");
    let mut output = String::with_capacity(line.len());
    let mut rest = line.as_str();

    while let Some(start) = rest.find("<xref:") {
        output.push_str(&rest[..start]);
        let after = &rest[start + 6..];
        // A uid never contains whitespace; `<xref:Foo.Bar, the …` (missing `>`) ends at the space.
        let whitespace_end = after
            .find(|ch: char| ch.is_whitespace())
            .unwrap_or(after.len());
        let (uid, consumed) = match after.find('>') {
            Some(close) if close < whitespace_end => (&after[..close], close + 1),
            _ => {
                let uid = after[..whitespace_end].trim_end_matches([',', '.', ';', ':', ')']);
                (uid, uid.len())
            }
        };

        if uid.is_empty() {
            output.push_str("&lt;xref:");
            rest = after;
            continue;
        }

        let with_type = uid.contains("displayProperty=nameWithType")
            || uid.contains("displayProperty=fullName");
        output.push_str(&link_html(uid, None, with_type, context));
        rest = &after[consumed..];
    }

    output.push_str(rest);
    let mut text = output;

    while let Some(start) = text.find("](xref:") {
        let after = &text[start + 7..];
        let Some(close) = after.find(')') else { break };
        let uid = after[..close].trim_end_matches('>');
        let url = match context.model.resolve(uid) {
            Some(target) => format!("{}{}", context.root, target.url),
            None => model::learn_url(uid),
        };
        text = format!("{}]({}){}", &text[..start], url, &after[close + 1..]);
    }

    absolutize_links(&text)
}

const LEARN: &str = "https://learn.microsoft.com/";
const REPO_BLOB: &str = "https://github.com/dotnet/dotnet-api-docs/blob/main/";

/// Site-relative links in Microsoft's docs (`/dotnet/…`, `~/includes/…`) point at
/// learn.microsoft.com or the repo; make them absolute so they work from our site.
fn absolutize_links(text: &str) -> String {
    text.replace("](/", &format!("]({LEARN}"))
        .replace("](~/", &format!("]({REPO_BLOB}"))
        .replace("href=\"/", &format!("href=\"{LEARN}"))
        .replace("href=\"~/", &format!("href=\"{REPO_BLOB}"))
}

pub fn markdown(source: &str, context: &DocContext) -> String {
    let pre = preprocess_markdown(source, context);
    render_markdown(&pre, context.heading_shift)
}

/// Sentences, not code: no code punctuation, mostly letters, and at least a few words.
fn looks_like_prose(text: &str) -> bool {
    let trimmed = text.trim();

    if trimmed.len() < 40 || trimmed.contains([';', '{', '}', '=', '(', ')', '<', '>', '[', ']']) {
        // Parentheses are common in prose, but so is code; only allow them with a sentence end.
        let sentence = trimmed.ends_with('.') || trimmed.ends_with(':');
        let code_chars = trimmed
            .chars()
            .filter(|ch| matches!(ch, ';' | '{' | '}' | '=' | '<' | '>' | '[' | ']'))
            .count();

        if !(sentence && code_chars == 0 && trimmed.len() >= 40) {
            return false;
        }
    }

    let letters = trimmed
        .chars()
        .filter(|ch| {
            ch.is_alphabetic()
                || *ch == ' '
                || *ch == '`'
                || *ch == '\''
                || *ch == ','
                || *ch == '.'
        })
        .count();

    letters * 100 / trimmed.len() > 90 && trimmed.split_whitespace().count() >= 8
}

/// Render `CommonMark` (with GFM tables), highlighting C# code blocks.
pub fn render_markdown(source: &str, heading_shift: u8) -> String {
    let opts = Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH;
    let mut events = Vec::new();
    // (language, text, is indented)
    let mut code: Option<(String, String, bool)> = None;

    for event in Parser::new_ext(source, opts) {
        match event {
            Event::Start(Tag::CodeBlock(kind)) => {
                let (lang, indented) = match kind {
                    CodeBlockKind::Fenced(language) => (language.to_string(), false),
                    CodeBlockKind::Indented => (String::new(), true),
                };
                code = Some((lang, String::new(), indented));
            }
            Event::Text(text) if code.is_some() => code.as_mut().unwrap().1.push_str(&text),
            Event::End(TagEnd::CodeBlock) => {
                if let Some((lang, text, indented)) = code.take() {
                    let text = dedent(&text);
                    // Prose that only *looks* like an indented code block (over-indented
                    // paragraphs in the source) is rendered as text again.
                    if indented && looks_like_prose(&text) {
                        events.push(Event::Html(render_markdown(&text, heading_shift).into()));
                        continue;
                    }

                    let lang_l = lang.to_lowercase();
                    let is_csharp = lang_l.is_empty()
                        || lang_l.contains("csharp")
                        || lang_l == "cs"
                        || lang_l == "c#";
                    let body = if is_csharp {
                        highlight::csharp_plain(text.trim_end())
                    } else {
                        escape(text.trim_end())
                    };
                    events.push(Event::Html(format!("{}\n", code_block(&body, "")).into()));
                }
            }

            Event::Start(Tag::Heading {
                level,
                id,
                classes,
                attrs,
            }) => events.push(Event::Start(Tag::Heading {
                level: shift(level, heading_shift),
                id,
                classes,
                attrs,
            })),
            Event::End(TagEnd::Heading(level)) => {
                events.push(Event::End(TagEnd::Heading(shift(level, heading_shift))));
            }
            other => events.push(other),
        }
    }

    let mut html = String::new();
    pulldown_cmark::html::push_html(&mut html, events.into_iter());

    html
}

/// A code block in rustdoc's markup: `pre.rust` gets rustdoc's token colors
/// (`.kw`, `.string`, `.number`, `.comment`) and main.js adds its copy button.
pub fn code_block(highlighted: &str, extra_attrs: &str) -> String {
    format!(
        "<div class=\"example-wrap\"><pre class=\"rust\"{extra_attrs}><code>{highlighted}</code></pre></div>"
    )
}

fn shift(level: HeadingLevel, amount: u8) -> HeadingLevel {
    let level_number = (level as u8 + amount).min(6);
    HeadingLevel::try_from(level_number as usize).unwrap_or(HeadingLevel::H6)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dedents() {
        assert_eq!(dedent("\n    a\n      b\n"), "a\n  b");
        assert_eq!(dedent("\tx\n\t\ty"), "x\n    y", "tabs expand to 4 columns");
    }

    #[test]
    fn code_blocks_use_rustdocs_markup() {
        assert_eq!(
            code_block("x", ""),
            "<div class=\"example-wrap\"><pre class=\"rust\"><code>x</code></pre></div>"
        );
        let html = render_markdown("```csharp\nint x = 1;\n```", 0);
        assert!(
            html.contains("example-wrap") && html.contains("<span class=\"kw\">int</span>"),
            "{html}"
        );
        // Other languages are escaped, not highlighted as C#.
        assert!(!render_markdown("```fsharp\nlet x = 1\n```", 0).contains("class=\"kw\""));
    }

    #[test]
    fn paragraphs_split_blocks() {
        assert_eq!(paragraphs("a<pre>x</pre>b"), "<p>a</p><pre>x</pre><p>b</p>");
    }

    #[test]
    fn fallback_names() {
        assert_eq!(
            fallback_display("M:System.Text.StringBuilder.Append(System.Char)", false),
            "Append"
        );
        assert_eq!(
            fallback_display("M:System.Text.StringBuilder.Append(System.Char)", true),
            "StringBuilder.Append"
        );
        assert_eq!(
            fallback_display("T:System.Collections.Generic.List`1", false),
            "List"
        );
    }

    #[test]
    fn markdown_highlights_csharp_and_shifts_headings() {
        let html = render_markdown("## Remarks\n\n```csharp\nint x = 1;\n```\n", 2);
        assert!(html.contains("<h4>Remarks</h4>"));
        assert!(html.contains(r#"<span class="kw">int</span>"#));
    }

    #[test]
    fn strips_tags() {
        assert_eq!(
            strip_tags("<a href=\"x\"><code>List&lt;T&gt;</code></a> rocks"),
            "List<T> rocks"
        );
    }
}

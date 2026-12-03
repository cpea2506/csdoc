//! Turns ECMA `<Docs>` content into HTML.
//!
//! Two dialects meet here: XML doc tags (`<see cref>`, `<paramref>`, `<list>`, …)
//! and DocFX markdown inside `<format type="text/markdown"><![CDATA[…]]>` with
//! `<xref:uid>` links, `:::code` snippet directives and `> [!NOTE]` alerts.

use crate::highlight::{self, escape};
use crate::model::{self, Model};
use pulldown_cmark::{CodeBlockKind, Event, HeadingLevel, Options, Parser, Tag, TagEnd};
use roxmltree::Node;
use std::path::Path;

pub struct DocCtx<'a> {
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
    let t = html.trim();
    t.is_empty() || t == "To be added." || t == "<p>To be added.</p>"
}

pub fn parse_docs(src: &str, ctx: &DocCtx) -> Docs {
    let mut d = Docs::default();
    if src.is_empty() {
        return d;
    }
    let Ok(doc) = roxmltree::Document::parse(src) else {
        return d;
    };
    for n in doc.root_element().children().filter(|n| n.is_element()) {
        let html = || {
            let h = children_html(n, ctx);
            if is_placeholder(&h) { String::new() } else { h }
        };
        match n.tag_name().name() {
            "summary" => d.summary = html(),
            "remarks" => d.remarks = html(),
            "example" => d.example = html(),
            "returns" => d.returns = html(),
            "value" => d.value = html(),
            "param" => d
                .params
                .push((n.attribute("name").unwrap_or_default().to_string(), html())),
            "typeparam" => d
                .type_params
                .push((n.attribute("name").unwrap_or_default().to_string(), html())),
            "exception" => {
                let cref = n.attribute("cref").unwrap_or_default();
                d.exceptions
                    .push((link_html(cref, None, false, ctx), html()));
            }
            "altmember" | "seealso" => {
                if let Some(cref) = n.attribute("cref") {
                    d.see_also.push(link_html(cref, None, true, ctx));
                }
            }
            _ => {}
        }
    }
    d
}

/// Render only a `<summary>…</summary>` source fragment (used on listing pages).
pub fn summary_html(src: &str, ctx: &DocCtx) -> String {
    if src.is_empty() {
        return String::new();
    }
    match roxmltree::Document::parse(src) {
        Ok(doc) => {
            let h = children_html(doc.root_element(), ctx);
            if is_placeholder(&h) { String::new() } else { h }
        }
        Err(_) => String::new(),
    }
}

/// First sentence of an HTML summary, for one-line descriptions.
pub fn first_sentence_text(html: &str) -> String {
    let text = strip_tags(html);
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    match text.find(". ") {
        Some(i) if i < 300 => text[..=i].to_string(),
        _ if text.chars().count() > 300 => text.chars().take(297).collect::<String>() + "…",
        _ => text,
    }
}

pub fn strip_tags(html: &str) -> String {
    let mut out = String::with_capacity(html.len());
    let mut in_tag = false;
    for c in html.chars() {
        match c {
            '<' => in_tag = true,
            '>' => in_tag = false,
            _ if !in_tag => out.push(c),
            _ => {}
        }
    }
    out.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&amp;", "&")
}

/// Link to a cref / uid. Unknown targets go to learn.microsoft.com.
pub fn link_html(cref: &str, text: Option<&str>, name_with_type: bool, ctx: &DocCtx) -> String {
    if cref.is_empty() {
        return text.map(escape).unwrap_or_default();
    }
    let (href, class, display) = match ctx.model.resolve(cref) {
        Some(t) => {
            let display = if name_with_type {
                &t.qualified
            } else {
                &t.short
            };
            (format!("{}{}", ctx.root, t.url), t.class, display.clone())
        }
        None => (
            model::learn_url(cref),
            "external",
            fallback_display(cref, name_with_type),
        ),
    };
    let display = text.map(str::to_string).unwrap_or(display);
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
    let clean = |s: &str| {
        let s = s.split('`').next().unwrap_or(s);
        s.replace("#ctor", "")
    };
    let last = parts.last().map(|s| clean(s)).unwrap_or_default();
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
        || text.lines().any(|l| {
            let t = l.trim_start();
            t.starts_with("## ")
                || t.starts_with("# ")
                || t.starts_with("### ")
                || t.starts_with("> [!")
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
fn text_html(text: &str, ctx: &DocCtx) -> String {
    if has_block_markdown(text) {
        return markdown(text, ctx);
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
    let src = strip_inline_includes(&rewrite_xrefs(&escape_md_text(&collapsed), ctx));
    let html = render_markdown(&src, 0);
    let t = html.trim();
    let inner = t
        .strip_prefix("<p>")
        .and_then(|r| r.strip_suffix("</p>"))
        .unwrap_or(t);
    format!("{lead}{inner}{trail}")
}

/// Escape `&`, `<`, `>` in prose for markdown, except `<xref:…>` tokens (rewritten later).
fn escape_md_text(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 16);
    let mut rest = s;
    while let Some(i) = rest.find("<xref:") {
        out.push_str(&escape_text_only(&rest[..i]));
        let after = &rest[i..];
        let end = after.find('>').map(|j| j + 1).unwrap_or(after.len());
        out.push_str(&after[..end]);
        rest = &after[end..];
    }
    out.push_str(&escape_text_only(rest));
    out
}

fn escape_text_only(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

fn children_html(node: Node, ctx: &DocCtx) -> String {
    let mut out = String::new();
    for c in node.children() {
        node_html(c, ctx, &mut out);
    }
    out
}

fn node_html(n: Node, ctx: &DocCtx, out: &mut String) {
    if n.is_text() {
        out.push_str(&text_html(n.text().unwrap_or_default(), ctx));
        return;
    }
    if !n.is_element() {
        return;
    }
    match n.tag_name().name() {
        "see" | "seealso" => {
            if let Some(cref) = n.attribute("cref") {
                let text = n.text().map(str::trim).filter(|t| !t.is_empty());
                out.push_str(&link_html(cref, text, false, ctx));
            } else if let Some(word) = n.attribute("langword") {
                out.push_str(&langword_html(word));
            } else if let Some(href) = n.attribute("href").map(str::trim) {
                let text = n.text().map(str::trim).filter(|t| !t.is_empty());
                if let Some(uid) = href.strip_prefix("xref:") {
                    out.push_str(&link_html(uid, text, false, ctx));
                    return;
                }
                let inner = children_html(n, ctx);
                let inner = if inner.trim().is_empty() {
                    escape(href)
                } else {
                    inner
                };
                out.push_str(&format!(
                    "<a href=\"{}\">{inner}</a>",
                    escape(&absolute_learn(href))
                ));
            }
        }
        "paramref" | "typeparamref" => {
            out.push_str(&format!(
                "<code>{}</code>",
                escape(n.attribute("name").unwrap_or_default())
            ));
        }
        "c" => out.push_str(&format!("<code>{}</code>", children_html(n, ctx))),
        "code" => {
            let text = n.text().unwrap_or_default();
            out.push_str(&code_block(&highlight::csharp_plain(&dedent(text)), ""));
        }
        // A <para> may contain <code> or <list>: never nest those blocks inside <p>.
        "para" | "p" => out.push_str(&paragraphs(&children_html(n, ctx))),
        "b" | "strong" => out.push_str(&format!("<strong>{}</strong>", children_html(n, ctx))),
        "i" | "em" => out.push_str(&format!("<em>{}</em>", children_html(n, ctx))),
        "br" => out.push_str("<br>"),
        "a" => {
            let href = n.attribute("href").unwrap_or("#");
            out.push_str(&format!(
                "<a href=\"{}\">{}</a>",
                escape(&absolute_learn(href)),
                children_html(n, ctx)
            ));
        }
        "list" => list_html(n, ctx, out),
        "format" => {
            if n.attribute("type") == Some("text/markdown") {
                out.push_str(&markdown(n.text().unwrap_or_default(), ctx));
            } else {
                out.push_str(&children_html(n, ctx));
            }
        }
        _ => out.push_str(&children_html(n, ctx)),
    }
}

fn list_html(n: Node, ctx: &DocCtx, out: &mut String) {
    let kind = n.attribute("type").unwrap_or("bullet");
    let part = |item: Node, tag: &str| {
        item.children()
            .find(|c| c.has_tag_name(tag))
            .map(|c| children_html(c, ctx))
    };
    if kind == "table" {
        out.push_str("<table>");
        for item in n.children().filter(|c| c.is_element()) {
            let cell = if item.has_tag_name("listheader") {
                "th"
            } else {
                "td"
            };
            let term = part(item, "term").unwrap_or_default();
            let desc = part(item, "description").unwrap_or_default();
            out.push_str(&format!(
                "<tr><{cell}>{term}</{cell}><{cell}>{desc}</{cell}></tr>"
            ));
        }
        out.push_str("</table>");
        return;
    }
    let tag = if kind == "number" { "ol" } else { "ul" };
    out.push_str(&format!("<{tag}>"));
    for item in n.children().filter(|c| c.has_tag_name("item")) {
        let term = part(item, "term");
        let desc = part(item, "description");
        out.push_str("<li>");
        match (term, desc) {
            (Some(t), Some(d)) => out.push_str(&format!("<strong>{t}</strong> — {d}")),
            (Some(t), None) => out.push_str(&t),
            (None, Some(d)) => out.push_str(&d),
            (None, None) => out.push_str(&children_html(item, ctx)),
        }
        out.push_str("</li>");
    }
    out.push_str(&format!("</{tag}>"));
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
    let mut out = String::with_capacity(text.len() + 32);
    let mut col = 0;
    for c in text.chars() {
        match c {
            '\t' => {
                let n = 4 - col % 4;
                out.extend(std::iter::repeat_n(' ', n));
                col += n;
            }
            '\n' => {
                out.push(c);
                col = 0;
            }
            _ => {
                out.push(c);
                col += 1;
            }
        }
    }
    out
}

/// Remove common leading indentation and blank edge lines. Tabs are expanded to
/// 4 spaces first, so mixed tab/space indentation stays aligned.
pub fn dedent(text: &str) -> String {
    let expanded = expand_tabs(text);
    let lines: Vec<&str> = expanded.lines().map(|l| l.trim_end()).collect();
    let start = lines.iter().position(|l| !l.trim().is_empty()).unwrap_or(0);
    let end = lines
        .iter()
        .rposition(|l| !l.trim().is_empty())
        .map(|i| i + 1)
        .unwrap_or(0);
    let lines = &lines[start..end.max(start)];
    let indent = lines
        .iter()
        .filter(|l| !l.trim().is_empty())
        .map(|l| l.len() - l.trim_start().len())
        .min()
        .unwrap_or(0);
    lines
        .iter()
        .map(|l| {
            if l.len() >= indent {
                &l[indent..]
            } else {
                l.trim_start()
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

/// Name of the block element whose start tag begins at `s`, if any.
fn block_start(s: &str) -> Option<&'static str> {
    let rest = s.strip_prefix('<')?;
    BLOCK_ELEMENTS.iter().copied().find(|name| {
        rest.strip_prefix(name)
            .and_then(|r| r.chars().next())
            .is_some_and(|c| c == '>' || c == ' ' || c == '/')
    })
}

/// End index (exclusive) of the element `name` that starts at `start`, honoring nesting.
fn element_end(html: &str, start: usize, name: &str) -> usize {
    let open = format!("<{name}");
    let close = format!("</{name}>");
    let mut depth = 0;
    let mut i = start;
    while i < html.len() {
        let rest = &html[i..];
        if rest.starts_with(&close) {
            depth -= 1;
            i += close.len();
            if depth == 0 {
                return i;
            }
            continue;
        }
        if rest.starts_with(&open) && block_start(rest) == Some(name) {
            depth += 1;
        }
        i += rest.chars().next().map(char::len_utf8).unwrap_or(1);
    }
    html.len()
}

/// Wrap runs of inline HTML in `<p>` while passing block elements through untouched.
/// A block inside `<p>` is invalid HTML: browsers close the paragraph early and the
/// layout breaks (lists, code blocks and tables jump out of their context).
pub fn paragraphs(html: &str) -> String {
    let mut out = String::with_capacity(html.len() + 16);
    let mut inline = String::new();
    let flush = |inline: &mut String, out: &mut String| {
        let t = inline.trim();
        if !t.is_empty() {
            out.push_str("<p>");
            out.push_str(t);
            out.push_str("</p>");
        }
        inline.clear();
    };
    let mut i = 0;
    while i < html.len() {
        let rest = &html[i..];
        if let Some(name) = block_start(rest) {
            flush(&mut inline, &mut out);
            let end = element_end(html, i, name);
            out.push_str(&html[i..end]);
            i = end;
            continue;
        }
        let c = rest.chars().next().unwrap();
        inline.push(c);
        i += c.len_utf8();
    }
    flush(&mut inline, &mut out);
    out
}

// ---------------------------------------------------------------------------
// Markdown
// ---------------------------------------------------------------------------

fn attr<'a>(directive: &'a str, name: &str) -> Option<&'a str> {
    let pat = format!("{name}=\"");
    let start = directive.find(&pat)? + pat.len();
    let end = directive[start..].find('"')? + start;
    Some(&directive[start..end])
}

/// Load a snippet file region: `id="snippet1"` matches `// <snippet1>` … `// </snippet1>`.
pub fn load_snippet(repo: &Path, source: &str, id: Option<&str>) -> Option<String> {
    let rel = source.trim_start_matches("~/").trim_start_matches('/');
    let text = std::fs::read_to_string(repo.join(rel)).ok()?;
    let text = text.trim_start_matches('\u{feff}');
    let Some(id) = id else {
        return Some(dedent(text));
    };
    let id_l = id.to_lowercase();
    let open = format!("<{id_l}>");
    let close = format!("</{id_l}>");
    let mut collecting = false;
    let mut found = false;
    let mut buf = Vec::new();
    for line in text.lines() {
        let l = line.to_lowercase();
        let is_marker = l.trim_start().starts_with("//")
            || l.trim_start().starts_with("/*")
            || l.trim_start().starts_with("#region");
        if is_marker && l.contains(&close) {
            collecting = false;
            continue;
        }
        if is_marker && l.contains(&open) {
            collecting = true;
            found = true;
            continue;
        }
        if collecting {
            // Drop nested snippet markers of other ids.
            let t = l.trim_start();
            if t.starts_with("//") && (t.contains("<snippet") || t.contains("</snippet")) {
                continue;
            }
            buf.push(line);
        }
    }
    if found {
        Some(dedent(&buf.join("\n")))
    } else {
        None
    }
}

fn learn_snippet_url(source: &str) -> String {
    let rel = source.trim_start_matches("~/");
    format!("https://github.com/dotnet/dotnet-api-docs/blob/main/{rel}")
}

/// Rewrite DocFX-specific syntax into CommonMark + inline HTML.
fn preprocess_markdown(src: &str, ctx: &DocCtx) -> String {
    let mut out = String::with_capacity(src.len() + 64);
    // CDATA blocks are often indented as a whole; that would turn every line into an
    // indented code block, so remove the common indentation first.
    let src = dedent(src);
    let mut in_fence = false;
    for line in src.lines() {
        let t = line.trim();
        // Fenced code is passed through untouched (no xref/alert rewriting inside code).
        if t.starts_with("```") {
            in_fence = !in_fence;
            out.push_str(t);
            out.push('\n');
            continue;
        }
        if in_fence {
            out.push_str(line);
            out.push('\n');
            continue;
        }
        // Snippets keep the directive's indentation so a snippet inside a list item stays
        // inside that item (an unindented fence would end the list and turn the following
        // indented paragraphs into code blocks).
        let indent = &line[..line.len() - line.trim_start().len()];
        let push_fenced = |out: &mut String, code: &str| {
            out.push('\n');
            out.push_str(indent);
            out.push_str("```csharp\n");
            for l in code.lines() {
                if !l.is_empty() {
                    out.push_str(indent);
                }
                out.push_str(l);
                out.push('\n');
            }
            out.push_str(indent);
            out.push_str("```\n");
        };
        // :::code language="csharp" source="~/snippets/..." id="Snippet1":::
        if t.starts_with(":::code") {
            if attr(t, "language") == Some("csharp")
                && let Some(source) = attr(t, "source")
            {
                match load_snippet(ctx.repo, source, attr(t, "id")) {
                    Some(code) => push_fenced(&mut out, &code),
                    None => out.push_str(&format!(
                        "\n{indent}<a href=\"{}\">View C# example source</a>\n",
                        learn_snippet_url(source)
                    )),
                }
            }
            continue;
        }
        // DocFX layout directives (`:::row:::`, `:::column:::`, `:::image …:::`) have no equivalent.
        if t.starts_with(":::") {
            continue;
        }
        // Legacy: [!code-csharp[Name#1](~/snippets/csharp/...cs#Snippet1)]
        if let Some(rest) = t.strip_prefix("[!code-") {
            if (rest.starts_with("csharp[") || rest.starts_with("cs["))
                && let (Some(a), Some(b)) = (t.find("]("), t.rfind(')'))
            {
                let target = &t[a + 2..b];
                let (path, id) = match target.split_once('#') {
                    Some((p, i)) => (p, Some(i)),
                    None => (target, None),
                };
                if let Some(code) = load_snippet(ctx.repo, path, id) {
                    push_fenced(&mut out, &code);
                }
            }
            continue;
        }
        if t.starts_with("[!INCLUDE") || t.starts_with("> [!INCLUDE") {
            continue;
        }
        // `<a name="x"></a>` link targets alone on a line would become empty paragraphs;
        // an empty `<div id>` is an HTML block in CommonMark and keeps the target.
        if let Some(name) = t
            .strip_prefix("<a name=\"")
            .and_then(|r| r.split_once("\"></a>"))
            .filter(|(_, rest)| rest.trim().is_empty())
            .map(|(n, _)| n)
        {
            // The blank line ends the HTML block; otherwise a `## Heading` right below
            // would be swallowed into it as raw text.
            out.push_str(&format!("<div id=\"{}\"></div>\n\n", escape(name)));
            continue;
        }
        // > [!NOTE] -> > **Note**
        let mut line = fix_dangling_link(&xml_doc_tags_to_html(
            &strip_stray_doc_tags(&strip_inline_includes(line)),
            ctx,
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
        out.push_str(&rewrite_xrefs(&line, ctx));
        out.push('\n');
    }
    out
}

/// Structural XML doc tags that sometimes leak into markdown text (e.g. a literal
/// `</remarks>` inside a CDATA block); as raw HTML they would close random elements.
fn strip_stray_doc_tags(line: &str) -> String {
    let mut s = line.to_string();
    for tag in [
        "remarks", "summary", "returns", "value", "example", "para", "format",
    ] {
        for t in [format!("<{tag}>"), format!("</{tag}>")] {
            if s.contains(&t) {
                s = s.replace(&t, if tag == "para" { "\n\n" } else { "" });
            }
        }
    }
    s
}

/// XML doc tags written inside markdown (`<see cref="…"/>`, `<see langword="…"/>`,
/// `<paramref name="…"/>`, `<c>…</c>`) become the same HTML as in XML docs.
/// Left as-is, markdown passes them through as unknown tags (invisible text), and a
/// backtick in a cref (`List`1`) even starts a code span.
fn xml_doc_tags_to_html(line: &str, ctx: &DocCtx) -> String {
    if !line.contains('<') {
        return line.to_string();
    }
    let mut out = String::with_capacity(line.len());
    let mut rest = line;
    loop {
        let next = ["<see ", "<seealso ", "<paramref ", "<typeparamref ", "<c>"]
            .iter()
            .filter_map(|p| rest.find(p).map(|i| (i, *p)))
            .min();
        let Some((i, prefix)) = next else { break };
        out.push_str(&rest[..i]);
        let tail = &rest[i..];
        if prefix == "<c>" {
            match tail.find("</c>") {
                Some(j) => {
                    out.push_str(&format!("<code>{}</code>", &tail[3..j]));
                    rest = &tail[j + 4..];
                }
                None => {
                    out.push_str("&lt;c&gt;");
                    rest = &tail[3..];
                }
            }
            continue;
        }
        let Some(gt) = tail.find('>') else {
            out.push_str(tail);
            rest = "";
            break;
        };
        let tag = &tail[..=gt];
        let self_closing = tag.ends_with("/>");
        let tag_name = prefix.trim_start_matches('<').trim();
        // `<see cref="X">text</see>` carries its own link text.
        let (inner, after) = if self_closing {
            (None, &tail[gt + 1..])
        } else {
            let close = format!("</{tag_name}>");
            match tail[gt + 1..].find(&close) {
                Some(k) => (
                    Some(tail[gt + 1..gt + 1 + k].trim()),
                    &tail[gt + 1 + k + close.len()..],
                ),
                None => (None, &tail[gt + 1..]),
            }
        };
        // Tolerate a missing closing quote: `<see cref="T:Foo`1>`.
        let cref = attr(tag, "cref").or_else(|| {
            tag.find("cref=\"").map(|i| {
                tag[i + 6..]
                    .trim_end_matches(|c: char| matches!(c, '>' | '/' | '"') || c.is_whitespace())
            })
        });
        let html = if let Some(cref) = cref {
            link_html(cref, inner.filter(|t| !t.is_empty()), false, ctx)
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
        out.push_str(&html);
        rest = after;
    }
    out.push_str(rest);
    out
}

/// `… Standard](https://…)` with the opening `[` missing (a source typo) renders as raw
/// text; turn the dangling target into a visible link instead.
fn fix_dangling_link(line: &str) -> String {
    let mut out = line.to_string();
    let mut from = 0;
    while let Some(rel) = out[from..].find("](http") {
        let i = from + rel;
        let opened = out[..i].matches('[').count();
        let closed = out[..i].matches(']').count();
        let Some(end) = out[i..].find(')').map(|j| i + j) else {
            break;
        };
        if opened <= closed {
            let url = out[i + 2..end].to_string();
            let replacement = format!(" ([source]({url}))");
            out.replace_range(i..=end, &replacement);
            from = i + replacement.len();
        } else {
            from = end;
        }
    }
    out
}

/// Remove `[!INCLUDE[name](~/includes/file.md)]` tokens embedded in a line.
fn strip_inline_includes(line: &str) -> String {
    let mut s = line.to_string();
    while let Some(i) = s.find("[!INCLUDE") {
        // the token ends at the first ")]" after it
        match s[i..].find(")]") {
            Some(j) => s.replace_range(i..i + j + 2, ""),
            None => break,
        }
    }
    s
}

/// `<xref:uid>` -> inline link; `](xref:uid)` -> `](url)`; `](/dotnet/…)` -> absolute learn URL.
fn rewrite_xrefs(line: &str, ctx: &DocCtx) -> String {
    // Tolerate `[text](<xref:uid>)` and the malformed `[text](<xref:uid)`.
    let line = line.replace("](<xref:", "](xref:");
    let mut out = String::with_capacity(line.len());
    let mut rest = line.as_str();
    while let Some(i) = rest.find("<xref:") {
        out.push_str(&rest[..i]);
        let after = &rest[i + 6..];
        // A uid never contains whitespace; `<xref:Foo.Bar, the …` (missing `>`) ends at the space.
        let ws = after
            .find(|c: char| c.is_whitespace())
            .unwrap_or(after.len());
        let (uid, consumed) = match after.find('>') {
            Some(j) if j < ws => (&after[..j], j + 1),
            _ => {
                let uid = after[..ws].trim_end_matches([',', '.', ';', ':', ')']);
                (uid, uid.len())
            }
        };
        if uid.is_empty() {
            out.push_str("&lt;xref:");
            rest = after;
            continue;
        }
        let nwt = uid.contains("displayProperty=nameWithType")
            || uid.contains("displayProperty=fullName");
        out.push_str(&link_html(uid, None, nwt, ctx));
        rest = &after[consumed..];
    }
    out.push_str(rest);
    let mut s = out;
    while let Some(i) = s.find("](xref:") {
        let after = &s[i + 7..];
        let Some(j) = after.find(')') else { break };
        let uid = after[..j].trim_end_matches('>');
        let url = match ctx.model.resolve(uid) {
            Some(t) => format!("{}{}", ctx.root, t.url),
            None => model::learn_url(uid),
        };
        s = format!("{}]({}){}", &s[..i], url, &after[j + 1..]);
    }
    absolutize_links(&s)
}

const LEARN: &str = "https://learn.microsoft.com/";
const REPO_BLOB: &str = "https://github.com/dotnet/dotnet-api-docs/blob/main/";

/// Site-relative links in Microsoft's docs (`/dotnet/…`, `~/includes/…`) point at
/// learn.microsoft.com or the repo; make them absolute so they work from our site.
fn absolutize_links(s: &str) -> String {
    s.replace("](/", &format!("]({LEARN}"))
        .replace("](~/", &format!("]({REPO_BLOB}"))
        .replace("href=\"/", &format!("href=\"{LEARN}"))
        .replace("href=\"~/", &format!("href=\"{REPO_BLOB}"))
}

pub fn markdown(src: &str, ctx: &DocCtx) -> String {
    let pre = preprocess_markdown(src, ctx);
    render_markdown(&pre, ctx.heading_shift)
}

/// Sentences, not code: no code punctuation, mostly letters, and at least a few words.
fn looks_like_prose(text: &str) -> bool {
    let t = text.trim();
    if t.len() < 40 || t.contains([';', '{', '}', '=', '(', ')', '<', '>', '[', ']']) {
        // Parentheses are common in prose, but so is code; only allow them with a sentence end.
        let sentence = t.ends_with('.') || t.ends_with(':');
        let code_chars = t
            .chars()
            .filter(|c| matches!(c, ';' | '{' | '}' | '=' | '<' | '>' | '[' | ']'))
            .count();
        if !(sentence && code_chars == 0 && t.len() >= 40) {
            return false;
        }
    }
    let letters = t
        .chars()
        .filter(|c| {
            c.is_alphabetic() || *c == ' ' || *c == '`' || *c == '\'' || *c == ',' || *c == '.'
        })
        .count();
    letters * 100 / t.len() > 90 && t.split_whitespace().count() >= 8
}

/// Render CommonMark (with GFM tables), highlighting C# code blocks.
pub fn render_markdown(src: &str, heading_shift: u8) -> String {
    let opts = Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH;
    let mut events = Vec::new();
    // (language, text, indented?)
    let mut code: Option<(String, String, bool)> = None;
    for ev in Parser::new_ext(src, opts) {
        match ev {
            Event::Start(Tag::CodeBlock(kind)) => {
                let (lang, indented) = match kind {
                    CodeBlockKind::Fenced(l) => (l.to_string(), false),
                    CodeBlockKind::Indented => (String::new(), true),
                };
                code = Some((lang, String::new(), indented));
            }
            Event::Text(t) if code.is_some() => code.as_mut().unwrap().1.push_str(&t),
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
                events.push(Event::End(TagEnd::Heading(shift(level, heading_shift))))
            }
            e => events.push(e),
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

fn shift(level: HeadingLevel, by: u8) -> HeadingLevel {
    let n = (level as u8 + by).min(6);
    HeadingLevel::try_from(n as usize).unwrap_or(HeadingLevel::H6)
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
        // other languages are escaped, not highlighted as C#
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

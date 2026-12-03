//! Pass 2: write the static site.
//!
//! Pages use rustdoc's own HTML structure (`rustdoc-topbar`, `nav.sidebar`,
//! `#rustdoc-toc`, `.main-heading`, `details.toggle`, `.item-table`, …) so that
//! rustdoc's real stylesheet and scripts, copied from the Rust toolchain by
//! [`crate::assets`], provide the look, themes, settings, keyboard shortcuts and
//! collapsing. csdoc adds its own search, namespace sidebar and copy-path button as
//! WebAssembly (the `web` crate, built by `cargo xtask web`).

use crate::assets::Assets;
use crate::docs::{self, DocContext, Docs};
use crate::ecma::{self, EcmaMember, EcmaType};
use crate::examples::ExampleGenerator;
use crate::highlight::escape;
use crate::kind::{MemberKind, TypeKind};
use crate::model::{self, Model, NamespaceEntry, TypeEntry};
use crate::sig;
use crate::web_assets::WebAssets;
use anyhow::{Context, Result};
use rayon::prelude::*;
use std::fmt::Write as _;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

const CSDOC_CSS: &str = include_str!("../static/csdoc.css");
const PLACEHOLDER_JS: &str = include_str!("../static/csdoc-placeholder.js");
const LOGO: &str = include_str!("../static/logo.svg");

pub struct Site<'a> {
    pub model: &'a Model,
    pub output_dir: PathBuf,
    /// Root of the dotnet-api-docs checkout.
    pub repo: PathBuf,
    /// e.g. `.NET 10.0`
    pub version: String,
    /// The dotnet-api-docs commit and date, e.g. `1a2b3c4 2026-12-01`. Empty when unknown.
    pub source_rev: String,
    pub assets: Assets,
    /// The search, sidebar and copy-path code that runs in the browser.
    pub web: WebAssets,
}

#[derive(Default, Debug)]
pub struct Stats {
    pub pages: usize,
    pub bytes: usize,
    pub failed: usize,
    pub assets: usize,
}

struct Counter {
    pages: AtomicUsize,
    bytes: AtomicUsize,
    failed: AtomicUsize,
}

/// A member with its page anchor.
type MemberWithAnchor<'a> = (&'a EcmaMember, &'a String);

/// One page: everything the shell needs.
struct Page<'p> {
    root: &'p str,
    title: String,
    /// rustdoc body class: `mod`, `struct`, `trait`, `enum`, `type`, `mod sys`.
    body_class: &'p str,
    /// Text in the mobile top bar.
    topbar: String,
    sidebar: String,
    main: String,
}

fn root_for(url: &str) -> String {
    "../".repeat(url.matches('/').count())
}

fn github_xml_url(rel: &str) -> String {
    format!(
        "https://github.com/dotnet/dotnet-api-docs/blob/main/xml/{}",
        rel.replace('`', "%60")
    )
}

fn section_header(id: &str, title: &str, extra_class: &str) -> String {
    let class = if extra_class.is_empty() {
        "section-header".to_string()
    } else {
        format!("{extra_class} section-header")
    };
    format!(
        "<h2 id=\"{id}\" class=\"{class}\">{title}<a href=\"#{id}\" class=\"anchor\">§</a></h2>"
    )
}

fn top_doc(html: &str) -> String {
    format!(
        "<details class=\"toggle top-doc\" open><summary class=\"hideme\"><span>Expand description</span></summary><div class=\"docblock\">{html}</div></details>"
    )
}

/// Stability badges for item tables (`dt`).
fn short_badges(obsolete: bool, experimental: bool) -> String {
    let mut html = String::new();

    if obsolete {
        html.push_str("<wbr><span class=\"stab deprecated\" title=\"\">Obsolete</span>");
    }

    if experimental {
        html.push_str("<wbr><span class=\"stab unstable\" title=\"\">Experimental</span>");
    }

    html
}

/// rustdoc's `item-info` block shown under a heading or member signature.
fn item_info(obsolete: Option<&str>, experimental: bool) -> String {
    let mut html = String::new();

    if let Some(msg) = obsolete {
        let text = if msg.is_empty() {
            "Obsolete".to_string()
        } else {
            format!("Obsolete: {}", escape(msg))
        };
        let _ = write!(
            html,
            "<div class=\"stab deprecated\"><span class=\"emoji\">👎</span><span>{text}</span></div>"
        );
    }

    if experimental {
        html.push_str("<div class=\"stab unstable\"><span class=\"emoji\">🔬</span><span>This API is experimental.</span></div>");
    }

    if html.is_empty() {
        html
    } else {
        format!("<span class=\"item-info\">{html}</span>")
    }
}

fn ul_block(class: &str, items: &[(String, String)]) -> String {
    let mut html = format!("<ul class=\"block {class}\">");

    for (href, label) in items {
        let _ = write!(
            html,
            "<li><a href=\"{href}\" title=\"{t}\">{label}</a></li>",
            t = escape(&docs::strip_tags(label))
        );
    }

    html.push_str("</ul>");

    html
}

/// `System.Collections.Generic` -> `System.<wbr>Collections.<wbr>Generic` (for narrow sidebars).
fn path_with_word_breaks(path: &str) -> String {
    escape(path).replace('.', ".<wbr>")
}

impl Site<'_> {
    fn doc_context<'c>(&'c self, root: &'c str, heading_shift: u8) -> DocContext<'c> {
        DocContext {
            model: self.model,
            root,
            repo: &self.repo,
            heading_shift,
        }
    }

    fn write(&self, rel: &str, content: impl AsRef<[u8]>, counter: &Counter) -> Result<()> {
        let content = content.as_ref();

        let path = self.output_dir.join(rel);

        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }

        std::fs::write(&path, content).with_context(|| format!("writing {}", path.display()))?;
        counter.pages.fetch_add(1, Ordering::Relaxed);
        counter.bytes.fetch_add(content.len(), Ordering::Relaxed);

        Ok(())
    }

    pub fn build(&self) -> Result<Stats> {
        let counter = Counter {
            pages: AtomicUsize::new(0),
            bytes: AtomicUsize::new(0),
            failed: AtomicUsize::new(0),
        };
        std::fs::create_dir_all(&self.output_dir)?;
        let asset_count = self.assets.copy_to(&self.output_dir)?;
        self.write("static.files/csdoc.css", CSDOC_CSS, &counter)?;
        self.write(
            "static.files/csdoc-placeholder.js",
            PLACEHOLDER_JS,
            &counter,
        )?;

        for (name, content) in self.web.files() {
            self.write(&format!("static.files/{name}"), content, &counter)?;
        }

        self.write("static.files/csdoc-logo.svg", LOGO, &counter)?;
        self.write(
            "index.html",
            "<!DOCTYPE html><meta charset=\"utf-8\"><meta http-equiv=\"refresh\" content=\"0; url=System/index.html\"><title>Redirecting</title><a href=\"System/index.html\">System</a>",
            &counter,
        )?;
        self.write(
            "help.html",
            self.sys_page("Help", "Rustdoc help", ""),
            &counter,
        )?;
        self.write(
            "settings.html",
            self.sys_page(
                "Settings",
                "Rustdoc settings",
                &format!(
                    "<script defer src=\"./static.files/{}\"></script>",
                    self.assets.settings_js
                ),
            ),
            &counter,
        )?;

        self.write("System/all.html", self.all_items(), &counter)?;
        self.write("search.index/root.js", self.search_index(), &counter)?;

        self.model
            .namespaces
            .par_iter()
            .try_for_each(|(name, namespace_entry)| -> Result<()> {
                self.write(
                    &namespace_entry.url,
                    self.namespace_page(namespace_entry),
                    &counter,
                )?;
                self.write(
                    &format!("{}/csdoc-items.js", model::namespace_dir(name)),
                    self.namespace_items(namespace_entry),
                    &counter,
                )
            })?;

        self.model
            .types
            .par_iter()
            .for_each(|type_entry| match self.type_page(type_entry) {
                Ok(html) => {
                    if let Err(error) = self.write(&type_entry.url, &html, &counter) {
                        eprintln!("warning: {}: {error:#}", type_entry.url);
                        counter.failed.fetch_add(1, Ordering::Relaxed);
                    }
                }
                Err(error) => {
                    eprintln!("warning: {}: {error:#}", type_entry.docid);
                    counter.failed.fetch_add(1, Ordering::Relaxed);
                }
            });

        Ok(Stats {
            pages: counter.pages.into_inner(),
            bytes: counter.bytes.into_inner(),
            failed: counter.failed.into_inner(),
            assets: asset_count,
        })
    }

    // -----------------------------------------------------------------------
    // Shell (rustdoc's page skeleton)
    // -----------------------------------------------------------------------

    fn shell(&self, page: &Page) -> String {
        let assets = &self.assets;
        let root = page.root;
        let static_dir = format!("{root}static.files/");
        let source_rev = escape(&self.source_rev);
        // Like rustdoc's "(commit date)" line under the logo, and the credit in the footer.
        let (commit_line, footer_rev) = if source_rev.is_empty() {
            (String::new(), String::new())
        } else {
            (
                format!(
                    "<div class=\"version\" title=\"dotnet/dotnet-api-docs commit and date\">({source_rev})</div>"
                ),
                format!(" (api-docs {source_rev})"),
            )
        };
        let mut output = String::with_capacity(page.main.len() + page.sidebar.len() + 3000);
        let _ = write!(
            output,
            r##"<!DOCTYPE html><html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1.0"><meta name="generator" content="csdoc (rustdoc {rv} frontend)"><meta name="description" content="{desc}"><title>{title}</title><link rel="stylesheet" href="{static_dir}{normalize}"><link rel="stylesheet" href="{static_dir}{css}"><link rel="stylesheet" href="{static_dir}csdoc.css"><meta name="rustdoc-vars" data-root-path="{root}" data-static-root-path="{static_dir}" data-current-crate="System" data-themes="" data-resource-suffix="" data-rustdoc-version="{rv}" data-channel="stable" data-search-js="csdoc-placeholder.js" data-stringdex-js="csdoc-placeholder.js" data-settings-js="{settings}"><script src="{static_dir}{storage}"></script><script defer src="{static_dir}{main}"></script><script defer src="{static_dir}{web_script}"></script><noscript><link rel="stylesheet" href="{static_dir}{noscript}"></noscript><link rel="icon" type="image/svg+xml" href="{static_dir}csdoc-logo.svg"></head><body class="rustdoc {body}"><a class="skip-main-content" href="#main-content">Skip to main content</a><rustdoc-topbar><h2><a href="#">{topbar}</a></h2></rustdoc-topbar><nav class="sidebar"><div class="sidebar-crate"><a class="logo-container" href="{root}System/index.html"><img class="rust-logo" src="{static_dir}csdoc-logo.svg" alt="logo" width="128" height="128"></a><h2><a href="{root}System/index.html">System</a><span class="version">{version}</span></h2></div>{commit_line}<div class="sidebar-elems">{sidebar}</div></nav><div class="sidebar-resizer" title="Drag to resize sidebar"></div><main><div class="width-limiter"><section id="main-content" class="content" tabindex="-1">{{CSDOC_MAIN}}<p class="csdoc-footer">Generated by csdoc from <a href="https://github.com/dotnet/dotnet-api-docs">dotnet/dotnet-api-docs</a>{footer_rev}. Content © .NET Foundation and contributors (CC BY 4.0 / MIT).</p></section></div></main></body></html>"##,
            rv = escape(&assets.rustdoc_version),
            desc = escape(&format!("API documentation for {}", page.title)),
            title = escape(&page.title),
            normalize = assets.normalize_css,
            css = assets.rustdoc_css,
            settings = assets.settings_js,
            storage = assets.storage_js,
            main = assets.main_js,
            noscript = assets.noscript_css,
            body = page.body_class,
            topbar = page.topbar,
            version = escape(&self.version),
            sidebar = page.sidebar,
            commit_line = commit_line,
            footer_rev = footer_rev,
            web_script = self.web.script_name,
        );
        // The page body is spliced in afterwards so it is never parsed as a format string.
        output.replacen("{CSDOC_MAIN}", &page.main, 1)
    }

    /// rustdoc's `.main-heading`: breadcrumbs, `<h1>Kind <span>Name</span>`, copy button, toolbar, sub-heading.
    fn main_heading(
        breadcrumbs: &str,
        kind: &str,
        name_class: &str,
        name: &str,
        sub: &str,
    ) -> String {
        let bc = if breadcrumbs.is_empty() {
            String::new()
        } else {
            format!("<div class=\"rustdoc-breadcrumbs\">{breadcrumbs}</div>")
        };
        let cls = if name_class.is_empty() {
            String::new()
        } else {
            format!(" class=\"{name_class}\"")
        };
        let sub = if sub.is_empty() {
            String::new()
        } else {
            format!("<span class=\"sub-heading\">{sub} </span>")
        };
        format!(
            "<div class=\"main-heading\">{bc}<h1>{kind} <span{cls}>{}</span>&nbsp;<button id=\"copy-path\" title=\"Copy item path to clipboard\">Copy item path</button></h1><rustdoc-toolbar></rustdoc-toolbar>{sub}</div>",
            escape(name)
        )
    }

    /// Namespace path as linked breadcrumbs: `System.<wbr>Collections`.
    fn breadcrumbs(&self, namespace: &str, root: &str) -> String {
        if namespace.is_empty() {
            return String::new();
        }

        let parts: Vec<&str> = namespace.split('.').collect();
        (0..parts.len())
            .map(|end| {
                let full = parts[..=end].join(".");

                match self.model.namespaces.get(&full) {
                    Some(target) => format!(
                        "<a href=\"{root}{}\">{}</a>",
                        target.url,
                        escape(parts[end])
                    ),
                    None => escape(parts[end]),
                }
            })
            .collect::<Vec<_>>()
            .join(".<wbr>")
    }

    fn sys_page(&self, topbar: &str, h1: &str, extra: &str) -> String {
        let main = format!(
            "<div class=\"main-heading\"><h1>{h1}</h1><span class=\"out-of-band\"><a id=\"back\" href=\"javascript:void(0)\" onclick=\"history.back();\">Back</a></span></div><noscript><section>You need to enable JavaScript to use this page.</section></noscript>{extra}"
        );
        self.shell(&Page {
            root: "./",
            title: format!("{topbar} - .NET"),
            body_class: "mod sys",
            topbar: topbar.into(),
            sidebar: String::new(),
            main,
        })
    }

    fn item_table(rows: &[(String, String)]) -> String {
        let mut html = String::from("<dl class=\"item-table\">");

        for (name, desc) in rows {
            let _ = write!(html, "<dt>{name}</dt><dd>{desc}</dd>");
        }

        html.push_str("</dl>");

        html
    }

    fn type_rows(&self, idxs: &[usize], root: &str, context: &DocContext) -> Vec<(String, String)> {
        idxs.iter()
            .map(|&type_index| {
                let type_entry = &self.model.types[type_index];
                (
                    format!(
                        "<a class=\"{}\" href=\"{root}{}\" title=\"{} {}.{}\">{}</a>{}",
                        type_entry.kind.rustdoc_class(),
                        type_entry.url,
                        type_entry.kind.slug(),
                        escape(&type_entry.namespace),
                        escape(&type_entry.name),
                        escape(&type_entry.name),
                        short_badges(type_entry.obsolete, type_entry.experimental)
                    ),
                    docs::summary_html(&type_entry.summary, context),
                )
            })
            .collect()
    }

    fn namespace_rows(
        &self,
        names: &[String],
        root: &str,
        relative_to: Option<&str>,
        context: &DocContext,
    ) -> Vec<(String, String)> {
        names
            .iter()
            .filter_map(|namespace_name| self.model.namespaces.get(namespace_name))
            .map(|namespace_entry| {
                let label = relative_to
                    .and_then(|parent| namespace_entry.name.strip_prefix(parent))
                    .and_then(|remainder| remainder.strip_prefix('.'))
                    .unwrap_or(&namespace_entry.name);
                (
                    format!(
                        "<a class=\"mod\" href=\"{root}{}\" title=\"namespace {}\">{}</a>",
                        namespace_entry.url,
                        escape(&namespace_entry.name),
                        escape(label)
                    ),
                    docs::summary_html(&summary_of_docs(&namespace_entry.docs), context),
                )
            })
            .collect()
    }

    /// The C# keyword aliases (`int`, `string`, ...) as rustdoc's "Primitive Types", each
    /// described by the summary of the type it stands for.
    fn primitive_rows(&self, root: &str, context: &DocContext) -> Vec<(String, String)> {
        let mut aliases: Vec<_> = crate::aliases::all().collect();
        aliases.sort_unstable();
        aliases
            .into_iter()
            .filter_map(|(alias, docid)| {
                let type_entry = &self.model.types[*self.model.by_docid.get(docid)?];
                Some((
                    format!(
                        "<a class=\"primitive\" href=\"{root}{}\" title=\"primitive type {alias}\">{alias}</a>",
                        type_entry.url
                    ),
                    docs::summary_html(&type_entry.summary, context),
                ))
            })
            .collect()
    }

    /// Types grouped by kind: `(kind, indices)`.
    fn types_by_kind(&self, namespace_entry: &NamespaceEntry) -> Vec<(TypeKind, Vec<usize>)> {
        TypeKind::ALL
            .iter()
            .map(|kind| {
                (
                    *kind,
                    namespace_entry
                        .types
                        .iter()
                        .copied()
                        .filter(|type_index| self.model.types[*type_index].kind == *kind)
                        .collect::<Vec<_>>(),
                )
            })
            .filter(|(_, indices)| !indices.is_empty())
            .collect()
    }

    // -----------------------------------------------------------------------
    // Namespace pages
    // -----------------------------------------------------------------------

    fn namespace_page(&self, namespace_entry: &NamespaceEntry) -> String {
        let root = root_for(&namespace_entry.url);
        let context = self.doc_context(&root, 0);
        let parsed = docs::parse_docs(&namespace_entry.docs, &context);
        let (parent_path, short) = namespace_entry
            .name
            .rsplit_once('.')
            .unwrap_or(("", &namespace_entry.name));
        let mut main = Self::main_heading(
            &self.breadcrumbs(parent_path, &root),
            "Namespace",
            "",
            short,
            &format!(
                "<a href=\"{}\">Learn</a> · <a class=\"src\" href=\"{}\">Source</a>",
                model::learn_url(&namespace_entry.name),
                github_xml_url(&format!("ns-{}.xml", namespace_entry.name))
            ),
        );
        let body = add_heading_anchors(&format!("{}{}", wrap_p(&parsed.summary), parsed.remarks));

        if !body.trim().is_empty() {
            main.push_str(&top_doc(&body));
        }

        let (sections, items) = self.namespace_sections(namespace_entry, &root, &context);
        main.push_str(&sections);

        let nav = self.sibling_namespaces_nav(namespace_entry, &root);
        let sidebar = format!(
            "<section id=\"rustdoc-toc\"><h2 class=\"location\"><a href=\"#\">Namespace {}</a></h2><h3><a href=\"{}\">Namespace Items</a></h3>{}</section><div id=\"rustdoc-modnav\">{nav}</div>",
            escape(short),
            items.first().map_or("#", |first| first.0.as_str()),
            ul_block("", &items)
        );
        self.shell(&Page {
            root: &root,
            title: format!("{} - .NET", namespace_entry.name),
            body_class: "mod",
            topbar: format!("Namespace {}", escape(short)),
            sidebar,
            main,
        })
    }

    /// The item tables of a namespace page, and the (anchor, title) pairs for its sidebar.
    /// The System page starts with the primitive types and ends with the other top-level
    /// namespaces, like rustdoc's std.
    fn namespace_sections(
        &self,
        namespace_entry: &NamespaceEntry,
        root: &str,
        context: &DocContext,
    ) -> (String, Vec<(String, String)>) {
        let mut main = String::new();
        let mut items: Vec<(String, String)> = Vec::new();

        if namespace_entry.name == "System" {
            let prims = self.primitive_rows(root, context);

            if !prims.is_empty() {
                main.push_str(&section_header("primitives", "Primitive Types", ""));
                main.push_str(&Self::item_table(&prims));
                items.push(("#primitives".into(), "Primitive Types".into()));
            }
        }

        if !namespace_entry.children.is_empty() {
            main.push_str(&section_header("namespaces", "Namespaces", ""));
            main.push_str(&Self::item_table(&self.namespace_rows(
                &namespace_entry.children,
                root,
                Some(&namespace_entry.name),
                context,
            )));
            items.push(("#namespaces".into(), "Namespaces".into()));
        }

        if namespace_entry.name == "System" {
            let others: Vec<String> = self
                .model
                .namespaces
                .values()
                .filter(|namespace_entry| {
                    namespace_entry.parent.is_none() && namespace_entry.name != "System"
                })
                .map(|namespace_entry| namespace_entry.name.clone())
                .collect();

            if !others.is_empty() {
                main.push_str(&section_header("other-namespaces", "Other Namespaces", ""));
                main.push_str(&Self::item_table(
                    &self.namespace_rows(&others, root, None, context),
                ));
                items.push(("#other-namespaces".into(), "Other Namespaces".into()));
            }
        }

        for (kind, idxs) in self.types_by_kind(namespace_entry) {
            main.push_str(&section_header(kind.section_id(), kind.plural(), ""));
            main.push_str(&Self::item_table(&self.type_rows(&idxs, root, context)));
            items.push((format!("#{}", kind.section_id()), kind.plural().into()));
        }

        (main, items)
    }

    /// The sidebar list of the sibling namespaces ("In System.Collections").
    fn sibling_namespaces_nav(&self, namespace_entry: &NamespaceEntry, root: &str) -> String {
        let (parent_label, parent_url, siblings): (String, String, Vec<String>) =
            match &namespace_entry.parent {
                Some(parent) => (
                    parent.clone(),
                    format!("{root}{}", self.model.namespaces[parent].url),
                    self.model.namespaces[parent].children.clone(),
                ),
                None => (
                    ".NET".to_string(),
                    format!("{root}System/index.html"),
                    self.model
                        .namespaces
                        .values()
                        .filter(|namespace_entry| namespace_entry.parent.is_none())
                        .map(|namespace_entry| namespace_entry.name.clone())
                        .collect(),
                ),
            };
        let mut nav = format!(
            "<h2 class=\"in-crate\"><a href=\"{parent_url}\">In {}</a></h2><h3>Namespaces</h3><ul class=\"block mod\">",
            path_with_word_breaks(&parent_label)
        );

        for sibling in &siblings {
            let sibling_entry = &self.model.namespaces[sibling];
            let label = namespace_entry
                .parent
                .as_deref()
                .and_then(|parent| sibling.strip_prefix(parent))
                .and_then(|rest| rest.strip_prefix('.'))
                .unwrap_or(sibling);
            let current = if sibling == &namespace_entry.name {
                " class=\"current\""
            } else {
                ""
            };
            let _ = write!(
                nav,
                "<li{current}><a href=\"{root}{}\">{}</a></li>",
                sibling_entry.url,
                path_with_word_breaks(label)
            );
        }

        nav.push_str("</ul>");

        nav
    }

    /// Per-namespace item list for the sidebar of type pages (shown by web/src/page.rs).
    fn namespace_items(&self, namespace_entry: &NamespaceEntry) -> String {
        let mut map = serde_json::Map::new();

        for (kind, idxs) in self.types_by_kind(namespace_entry) {
            let items: Vec<serde_json::Value> = idxs
                .iter()
                .map(|&type_index| {
                    let type_entry = &self.model.types[type_index];
                    serde_json::json!([
                        type_entry.name,
                        type_entry.url.rsplit('/').next().unwrap_or(&type_entry.url)
                    ])
                })
                .collect();
            map.insert(kind.slug().to_string(), serde_json::Value::Array(items));
        }

        format!("window.CSDOC_ITEMS = {};\n", serde_json::Value::Object(map))
    }

    // -----------------------------------------------------------------------
    // Type pages
    // -----------------------------------------------------------------------

    /// Re-parse a type file with the same framework member filter as pass 1,
    /// so member anchors match the link table exactly.
    fn load_type(&self, type_entry: &TypeEntry) -> Result<EcmaType> {
        let text = std::fs::read_to_string(self.model.xml_root.join(&type_entry.xml_rel))?;
        ecma::parse_type(
            &text,
            &self.model.moniker,
            &type_entry.namespace,
            &type_entry.member_ids,
        )
    }

    fn type_page(&self, type_entry: &TypeEntry) -> Result<String> {
        let et = self.load_type(type_entry)?;
        let root = root_for(&type_entry.url);
        let (body, sidebar_sections) = self.type_body(&et, &root);
        let assembly = et
            .assembly
            .as_deref()
            .map_or_default(|assembly| format!("{}.dll · ", escape(assembly)));
        let mut main = Self::main_heading(
            &self.breadcrumbs(&type_entry.namespace, &root),
            type_entry.kind.title(),
            type_entry.kind.rustdoc_class(),
            &type_entry.name,
            &format!(
                "{assembly}<a href=\"{}\">Learn</a> · <a class=\"src\" href=\"{}\">Source</a>",
                model::learn_url(&type_entry.docid),
                github_xml_url(&type_entry.xml_rel)
            ),
        );
        main.push_str(&body);
        let sidebar = format!(
            "<section id=\"rustdoc-toc\"><h2 class=\"location\"><a href=\"#\">{}</a></h2>{sidebar_sections}</section><div id=\"rustdoc-modnav\" data-csdoc-items=\"csdoc-items.js\" data-current=\"{}\"><h2><a href=\"index.html\">In {}</a></h2></div>",
            escape(&type_entry.name),
            escape(type_entry.url.rsplit('/').next().unwrap_or("")),
            path_with_word_breaks(&type_entry.namespace),
        );
        Ok(self.shell(&Page {
            root: &root,
            title: format!("{} in {} - .NET", type_entry.name, type_entry.namespace),
            body_class: type_entry.kind.rustdoc_class(),
            topbar: escape(&type_entry.name),
            sidebar,
            main,
        }))
    }

    /// Declaration, description and member sections. Returns (main html, sidebar sections html).
    fn type_body(&self, ecma_type: &EcmaType, root: &str) -> (String, String) {
        let context = self.doc_context(root, 0);
        let member_context = self.doc_context(root, 3);
        let mut main = String::new();
        let mut sidebar = String::new();

        main.push_str(&Self::type_declaration(ecma_type, &context));
        self.type_description(ecma_type, &context, &mut main, &mut sidebar);
        self.member_sections(ecma_type, &member_context, &mut main, &mut sidebar);
        self.inheritance_sections(ecma_type, &context, &mut main, &mut sidebar);

        (main, sidebar)
    }

    /// The signature block, with its obsolete or experimental notice.
    fn type_declaration(ecma_type: &EcmaType, context: &DocContext) -> String {
        let mut refs: Vec<&str> = Vec::new();

        if let Some(base_type) = &ecma_type.base {
            refs.push(base_type);
        }

        refs.extend(ecma_type.interfaces.iter().map(String::as_str));

        let mut html = String::new();
        let _ = write!(
            html,
            "<pre class=\"rust item-decl\"><code>{}</code></pre>",
            sig::render(&ecma_type.signature, &refs, context)
        );
        html.push_str(&item_info(
            ecma_type.obsolete.as_deref(),
            ecma_type.experimental,
        ));

        html
    }

    /// Summary, type parameters, remarks, examples and "see also", plus a "Sections" sidebar.
    fn type_description(
        &self,
        ecma_type: &EcmaType,
        context: &DocContext,
        main: &mut String,
        sidebar: &mut String,
    ) {
        let parsed_docs = docs::parse_docs(&ecma_type.docs, context);
        let mut desc = wrap_p(&parsed_docs.summary);

        if !parsed_docs.type_params.is_empty() {
            desc.push_str("<h2>Type Parameters</h2><ul>");

            for (name, description) in &parsed_docs.type_params {
                let _ = write!(
                    desc,
                    "<li><code>{}</code>: {}</li>",
                    escape(name),
                    strip_outer_p(description)
                );
            }

            desc.push_str("</ul>");
        }

        desc.push_str(&parsed_docs.remarks);

        if !parsed_docs.example.is_empty() {
            let _ = write!(desc, "<h2>Examples</h2>{}", parsed_docs.example);
        }

        if !desc.contains("<pre")
            && let Some(code) = ExampleGenerator::new(self.model, ecma_type).type_example()
        {
            let _ = write!(desc, "<h2>Examples</h2>{}", generated_block(&code));
        }

        if !parsed_docs.see_also.is_empty() {
            let items = parsed_docs
                .see_also
                .iter()
                .fold(String::new(), |mut html, item| {
                    let _ = write!(html, "<li>{item}</li>");
                    html
                });
            let _ = write!(desc, "<h2>See also</h2><ul>{items}</ul>");
        }

        let desc = add_heading_anchors(&desc);
        let toc = toc_from_headings(&desc);

        if !toc.is_empty() {
            let _ = write!(
                sidebar,
                "<h3><a href=\"#\">Sections</a></h3>{}",
                ul_block("top-toc", &toc)
            );
        }

        if !desc.trim().is_empty() {
            main.push_str(&top_doc(&desc));
        }
    }

    /// One section per member kind (constructors, methods, ...), then the explicit
    /// interface implementations.
    fn member_sections(
        &self,
        ecma_type: &EcmaType,
        context: &DocContext,
        main: &mut String,
        sidebar: &mut String,
    ) {
        let anchors = model::member_anchors(&ecma_type.members);
        let members: Vec<MemberWithAnchor> = ecma_type.members.iter().zip(anchors.iter()).collect();

        for kind in MemberKind::ALL {
            let group: Vec<&MemberWithAnchor> = members
                .iter()
                .filter(|(member, _)| member.kind == kind && !member.is_explicit_impl())
                .collect();

            if !group.is_empty() {
                self.member_kind_section(ecma_type, kind, &group, context, main, sidebar);
            }
        }

        let explicit: Vec<&MemberWithAnchor> = members
            .iter()
            .filter(|(member, _)| member.is_explicit_impl())
            .collect();

        if !explicit.is_empty() {
            self.explicit_impl_section(ecma_type, &explicit, context, main, sidebar);
        }
    }

    /// The section for all non-explicit members of one kind. Enum fields become "Variants".
    fn member_kind_section(
        &self,
        ecma_type: &EcmaType,
        kind: MemberKind,
        group: &[&MemberWithAnchor],
        context: &DocContext,
        main: &mut String,
        sidebar: &mut String,
    ) {
        let enum_variants = ecma_type.kind == TypeKind::Enum && kind == MemberKind::Field;
        let (section_id, title) = if enum_variants {
            ("variants", "Variants")
        } else {
            (kind.section_id(), kind.plural())
        };
        let mut links = Vec::new();
        let mut seen = std::collections::HashSet::new();

        if enum_variants {
            main.push_str(&section_header(section_id, title, "variants"));
            main.push_str("<div class=\"variants\">");

            for (member, anchor) in group {
                main.push_str(&Self::variant_html(member, anchor, context));
                links.push((format!("#{anchor}"), escape(&member.name)));
            }

            main.push_str("</div>");
        } else {
            main.push_str(&section_header(section_id, title, ""));
            main.push_str("<div class=\"impl-items\">");

            for (member, anchor) in group {
                main.push_str(&self.member_html(member, anchor, ecma_type, context));
                let label = if kind == MemberKind::Constructor {
                    model::simple_name(&ecma_type.name).to_string()
                } else {
                    member.name.clone()
                };

                // Overloads share one sidebar entry.
                if seen.insert(label.clone()) {
                    links.push((format!("#{anchor}"), escape(&label)));
                }
            }

            main.push_str("</div>");
        }

        let _ = write!(
            sidebar,
            "<h3><a href=\"#{section_id}\">{title}</a></h3>{}",
            ul_block(if enum_variants { "variant" } else { "method" }, &links)
        );
    }

    fn explicit_impl_section(
        &self,
        ecma_type: &EcmaType,
        explicit: &[&MemberWithAnchor],
        context: &DocContext,
        main: &mut String,
        sidebar: &mut String,
    ) {
        main.push_str(&section_header(
            "explicit-impls",
            "Explicit Interface Implementations",
            "",
        ));
        main.push_str("<div class=\"impl-items\">");
        let mut links = Vec::new();

        for (member, anchor) in explicit {
            main.push_str(&self.member_html(member, anchor, ecma_type, context));
            links.push((format!("#{anchor}"), escape(&member.name)));
        }

        main.push_str("</div>");
        let _ = write!(
            sidebar,
            "<h3><a href=\"#explicit-impls\">Explicit Interface Implementations</a></h3>{}",
            ul_block("method", &links)
        );
    }

    /// Base type and interfaces, as rustdoc "impl" sections.
    fn inheritance_sections(
        &self,
        ecma_type: &EcmaType,
        context: &DocContext,
        main: &mut String,
        sidebar: &mut String,
    ) {
        if let Some(base_type) = ecma_type.base.as_deref().filter(|base_type| {
            !matches!(
                *base_type,
                "System.Object" | "System.ValueType" | "System.Enum" | "System.MulticastDelegate"
            )
        }) {
            main.push_str(&section_header("base-type", "Base Type", ""));
            let _ = write!(
                main,
                "<div id=\"base-type-list\"><section id=\"impl-base\" class=\"impl\"><a href=\"#impl-base\" class=\"anchor\">§</a><h3 class=\"code-header\">{}</h3></section></div>",
                self.type_name_link(base_type, context)
            );
            let _ = write!(sidebar, "<h3><a href=\"#base-type\">Base Type</a></h3>");
        }

        if ecma_type.interfaces.is_empty() {
            return;
        }

        main.push_str(&section_header(
            "trait-implementations",
            "Interface Implementations",
            "",
        ));
        main.push_str("<div id=\"trait-implementations-list\">");
        let mut links = Vec::new();

        for (position, iface) in ecma_type.interfaces.iter().enumerate() {
            let impl_id = format!(
                "impl-{}",
                slugify(&short_type_display(iface)).if_empty(&position.to_string())
            );
            let _ = write!(
                main,
                "<section id=\"{impl_id}\" class=\"impl\"><a href=\"#{impl_id}\" class=\"anchor\">§</a><h3 class=\"code-header\">{}</h3></section>",
                self.type_name_link(iface, context)
            );
            links.push((format!("#{impl_id}"), escape(&short_type_display(iface))));
        }

        main.push_str("</div>");
        let _ = write!(
            sidebar,
            "<h3><a href=\"#trait-implementations\">Interface Implementations</a></h3>{}",
            ul_block("trait-implementation", &links)
        );
    }

    /// Link a full type name (`System.Collections.Generic.IList<T>`) to its page.
    fn type_name_link(&self, full: &str, context: &DocContext) -> String {
        let refs = sig::type_refs(full);
        let display = escape(&short_type_display(full));

        match refs.last().and_then(|(_, docid)| self.model.resolve(docid)) {
            Some(target) => format!(
                "<a class=\"{}\" href=\"{}{}\">{display}</a>",
                target.class, context.root, target.url
            ),
            None => match refs.last() {
                Some((_, docid)) => {
                    format!("<a href=\"{}\">{display}</a>", model::learn_url(docid))
                }
                None => display,
            },
        }
    }

    fn variant_html(member: &EcmaMember, anchor: &str, context: &DocContext) -> String {
        let name = match &member.value {
            Some(value) => format!("{} = {}", escape(&member.name), escape(value)),
            None => escape(&member.name),
        };
        let parsed_docs = docs::parse_docs(&member.docs, context);
        let body = wrap_p(&format!("{}{}", parsed_docs.summary, parsed_docs.remarks));
        let info = item_info(member.obsolete.as_deref(), member.experimental);
        let doc = if body.is_empty() {
            String::new()
        } else {
            format!("<div class=\"docblock\">{body}</div>")
        };
        format!(
            "<section id=\"{anchor}\" class=\"variant\"><a href=\"#{anchor}\" class=\"anchor\">§</a><h3 class=\"code-header\">{name}</h3></section>{info}{doc}"
        )
    }

    fn member_html(
        &self,
        member: &EcmaMember,
        anchor: &str,
        ecma_type: &EcmaType,
        context: &DocContext,
    ) -> String {
        let mut refs: Vec<&str> = member.param_types.iter().map(String::as_str).collect();

        if let Some(return_type_name) = &member.return_type {
            refs.push(return_type_name);
        }

        let sig_html = sig::render(&member.signature, &refs, context);
        let parsed_docs: Docs = docs::parse_docs(&member.docs, context);
        let mut body = wrap_p(&parsed_docs.summary);
        let list = |title: &str, items: &[(String, String)], code_names: bool| -> String {
            let items: Vec<&(String, String)> = items
                .iter()
                .filter(|(_, description)| !description.is_empty())
                .collect();

            if items.is_empty() {
                return String::new();
            }

            let mut html = format!("<h5>{title}</h5><ul>");

            for (parameter_name, description) in items {
                let name = if code_names {
                    format!("<code>{}</code>", escape(parameter_name))
                } else {
                    parameter_name.clone()
                };
                let _ = write!(html, "<li>{name}: {}</li>", strip_outer_p(description));
            }

            html.push_str("</ul>");

            html
        };
        body.push_str(&list("Type Parameters", &parsed_docs.type_params, true));
        body.push_str(&list("Parameters", &parsed_docs.params, true));

        if !parsed_docs.returns.is_empty() {
            let _ = write!(body, "<h5>Returns</h5>{}", wrap_p(&parsed_docs.returns));
        }

        if !parsed_docs.value.is_empty() {
            let _ = write!(
                body,
                "<h5>Property Value</h5>{}",
                wrap_p(&parsed_docs.value)
            );
        }

        body.push_str(&list("Exceptions", &parsed_docs.exceptions, false));
        body.push_str(&parsed_docs.remarks);

        if !parsed_docs.example.is_empty() {
            let _ = write!(body, "<h5>Examples</h5>{}", parsed_docs.example);
        }

        if !body.contains("<pre")
            && let Some(code) = ExampleGenerator::new(self.model, ecma_type).member_example(member)
        {
            let _ = write!(body, "<h5>Example</h5>{}", generated_block(&code));
        }

        for (position, (caption, code)) in ExampleGenerator::new(self.model, ecma_type)
            .member_edge_examples(member)
            .iter()
            .enumerate()
        {
            let title = if position == 0 {
                "Edge case"
            } else {
                "Another edge case"
            };
            let _ = write!(
                body,
                "<h5>{title}</h5><p>{caption}</p>{}",
                generated_block_note(
                    code,
                    "Edge case generated by csdoc from the signature and its documented behavior."
                )
            );
        }

        let info = item_info(member.obsolete.as_deref(), member.experimental);
        let header = format!(
            "<section id=\"{anchor}\" class=\"method\"><a class=\"src rightside\" href=\"{}\">Learn</a><a href=\"#{anchor}\" class=\"anchor\">§</a><h4 class=\"code-header\">{sig_html}</h4></section>",
            model::learn_url(&member.docid)
        );

        if body.trim().is_empty() && info.is_empty() {
            header
        } else {
            format!(
                "<details class=\"toggle method-toggle\" open><summary>{header}</summary>{info}<div class=\"docblock\">{body}</div></details>"
            )
        }
    }

    // -----------------------------------------------------------------------
    // all.html and search index
    // -----------------------------------------------------------------------

    fn all_items(&self) -> String {
        let root = "../";
        let mut main = String::from(
            "<div class=\"main-heading\"><h1>List of all items</h1><rustdoc-toolbar></rustdoc-toolbar></div>",
        );
        let mut items: Vec<(String, String)> = Vec::new();
        let mut section = |main: &mut String, id: &str, title: &str, items_html: String| {
            let _ = write!(
                main,
                "<h3 id=\"{id}\">{title}</h3><ul class=\"all-items\">{items_html}</ul>"
            );
            items.push((format!("#{id}"), title.to_string()));
        };
        let ns_lis: String =
            self.model
                .namespaces
                .values()
                .fold(String::new(), |mut html, namespace_entry| {
                    let _ = write!(
                        html,
                        "<li><a href=\"{root}{}\">{}</a></li>",
                        namespace_entry.url,
                        escape(&namespace_entry.name)
                    );
                    html
                });
        section(&mut main, "namespaces", "Namespaces", ns_lis);

        for kind in TypeKind::ALL {
            let mut types: Vec<&TypeEntry> = self
                .model
                .types
                .iter()
                .filter(|type_entry| type_entry.kind == kind)
                .collect();

            if types.is_empty() {
                continue;
            }

            types.sort_by(|left, right| {
                (&left.namespace, &left.name).cmp(&(&right.namespace, &right.name))
            });
            let lis: String = types.iter().fold(String::new(), |mut html, t| {
                let _ = write!(
                    html,
                    "<li><a href=\"{root}{}\">{}.{}</a></li>",
                    t.url,
                    escape(&t.namespace),
                    escape(&t.name)
                );
                html
            });
            section(&mut main, kind.section_id(), kind.plural(), lis);
        }

        let sidebar = format!(
            "<section id=\"rustdoc-toc\"><h3><a href=\"#namespaces\">Namespace Items</a></h3>{}</section><div id=\"rustdoc-modnav\"></div>",
            ul_block("", &items)
        );
        self.shell(&Page {
            root,
            title: "List of all items - .NET".into(),
            body_class: "mod sys",
            topbar: "All".into(),
            sidebar,
            main,
        })
    }

    /// `search.index/root.js`: main.js defines `window.rr_` and loads this file when search starts.
    /// Format: `{ns:[…], t:[[kind, nsIdx, name, url, desc]], m:[[kind, typeIdx, name, anchor]]}`.
    fn search_index(&self) -> String {
        // Kind codes must match `KINDS` in web/src/search.rs.
        fn type_code(type_kind: TypeKind) -> u8 {
            match type_kind {
                TypeKind::Class => 1,
                TypeKind::Struct => 2,
                TypeKind::Interface => 3,
                TypeKind::Enum => 4,
                TypeKind::Delegate => 5,
                TypeKind::Record => 6,
            }
        }
        fn member_code(member_kind: MemberKind) -> u8 {
            match member_kind {
                MemberKind::Constructor => 7,
                MemberKind::Method => 8,
                MemberKind::Property => 9,
                MemberKind::Field => 10,
                MemberKind::Event => 11,
                MemberKind::Operator => 12,
            }
        }

        let ns_names: Vec<&String> = self.model.namespaces.keys().collect();
        let ns_index: std::collections::HashMap<&str, usize> = ns_names
            .iter()
            .enumerate()
            .map(|(position, name)| (name.as_str(), position))
            .collect();
        let context = self.doc_context("", 0);
        let mut t_rows = Vec::new();
        let mut m_rows = Vec::new();

        for namespace_entry in self.model.namespaces.values() {
            let desc = docs::first_sentence_text(&docs::summary_html(
                &summary_of_docs(&namespace_entry.docs),
                &context,
            ));
            t_rows.push(serde_json::json!([
                0,
                ns_index[namespace_entry.name.as_str()],
                namespace_entry.name,
                namespace_entry.url,
                desc
            ]));
        }

        for type_entry in &self.model.types {
            let type_index = t_rows.len();
            let desc =
                docs::first_sentence_text(&docs::summary_html(&type_entry.summary, &context));
            t_rows.push(serde_json::json!([
                type_code(type_entry.kind),
                ns_index
                    .get(type_entry.namespace.as_str())
                    .copied()
                    .unwrap_or(0),
                type_entry.name,
                type_entry.url,
                desc
            ]));
            let mut seen = std::collections::HashSet::new();

            for member in &type_entry.members {
                if member.name.contains('.') && !member.name.starts_with('.') {
                    continue; // explicit interface implementations
                }

                let name = if member.kind == MemberKind::Constructor {
                    model::simple_name(&type_entry.name).to_string()
                } else {
                    member.name.clone()
                };

                if seen.insert((member.kind, name.clone())) {
                    m_rows.push(serde_json::json!([
                        member_code(member.kind),
                        type_index,
                        name,
                        member.anchor
                    ]));
                }
            }
        }

        format!(
            "(window.rr_ || function (d) {{ window.searchIndex = d; }})({});\n",
            serde_json::json!({ "ns": ns_names, "t": t_rows, "m": m_rows })
        )
    }
}

trait IfEmpty {
    fn if_empty(self, other: &str) -> String;
}
impl IfEmpty for String {
    fn if_empty(self, other: &str) -> String {
        if self.is_empty() {
            other.to_string()
        } else {
            self
        }
    }
}

/// A generated example in rustdoc's code-block markup, labeled so it is never mistaken for
/// Microsoft's docs. `using` lines are left out of the displayed code, like rustdoc's hidden
/// `# use` lines.
fn generated_block(code: &str) -> String {
    generated_block_note(
        code,
        "Example generated by csdoc from the signature; no official example exists.",
    )
}

fn generated_block_note(code: &str, note: &str) -> String {
    let body = code
        .lines()
        .filter(|line| !(line.starts_with("using ") && line.ends_with(';')))
        .collect::<Vec<_>>()
        .join("\n");
    crate::outputs::record(code);
    let note = if crate::outputs::has_output(code) {
        format!("{note} The output was recorded by running it on .NET 10.")
    } else {
        note.to_string()
    };
    let body = crate::outputs::with_output(code, body.trim());
    format!(
        "{}<p class=\"csdoc-generated-note\">{note}</p>",
        docs::code_block(
            &crate::highlight::csharp_plain(&body),
            " data-generated=\"\""
        )
    )
}

/// `<p>text</p>` -> `text` when the HTML is a single paragraph.
fn strip_outer_p(html: &str) -> String {
    let trimmed = html.trim();

    match trimmed
        .strip_prefix("<p>")
        .and_then(|rest| rest.strip_suffix("</p>"))
    {
        Some(inner) if !inner.contains("<p>") => inner.to_string(),
        _ => trimmed.to_string(),
    }
}

fn summary_of_docs(docs: &str) -> String {
    match (docs.find("<summary"), docs.find("</summary>")) {
        (Some(start), Some(end)) if end > start => docs[start..end + 10].to_string(),
        _ => String::new(),
    }
}

/// Wrap inline HTML in `<p>` without ever nesting block elements inside it.
fn wrap_p(html: &str) -> String {
    docs::paragraphs(html)
}

/// Give docblock headings ids and rustdoc's `§` doc-anchors.
fn add_heading_anchors(html: &str) -> String {
    let mut output = String::with_capacity(html.len() + 256);
    let mut rest = html;
    let mut used = std::collections::HashSet::new();

    while let Some(tag_start) = rest.find("<h") {
        let after = &rest[tag_start + 2..];
        let level = after.chars().next().filter(|ch| ('1'..='6').contains(ch));

        let Some(level) = level else {
            output.push_str(&rest[..tag_start + 2]);
            rest = after;
            continue;
        };

        if !after[1..].starts_with('>') {
            output.push_str(&rest[..tag_start + 2]);
            rest = after;
            continue;
        }

        let close = format!("</h{level}>");

        let Some(end) = after.find(&close) else {
            output.push_str(&rest[..tag_start + 2]);
            rest = after;
            continue;
        };
        let inner = &after[2..end];
        let base = slugify(&docs::strip_tags(inner)).if_empty("section");
        let mut id = base.clone();
        let mut suffix = 1;

        while !used.insert(id.clone()) {
            id = format!("{base}-{suffix}");
            suffix += 1;
        }

        output.push_str(&rest[..tag_start]);
        let _ = write!(
            output,
            "<h{level} id=\"{id}\"><a class=\"doc-anchor\" href=\"#{id}\">§</a>{inner}</h{level}>"
        );
        rest = &after[end + close.len()..];
    }

    output.push_str(rest);

    output
}

/// Sidebar "Sections" from `<h2 id>`/`<h3 id>` headings of a docblock.
fn toc_from_headings(html: &str) -> Vec<(String, String)> {
    let mut output = Vec::new();
    let mut rest = html;

    while let Some(attribute_start) = rest.find(" id=\"") {
        let before = &rest[..attribute_start];
        let is_heading = before.ends_with("<h2") || before.ends_with("<h3");
        let after = &rest[attribute_start + 5..];
        let Some(quote_end) = after.find('"') else {
            break;
        };
        let id = &after[..quote_end];

        if is_heading {
            let close = if before.ends_with("<h2") {
                "</h2>"
            } else {
                "</h3>"
            };

            if let Some(end) = after.find(close) {
                let text = docs::strip_tags(&after[quote_end + 2..end]).replace('§', "");
                output.push((format!("#{id}"), escape(text.trim())));
            }
        }
        rest = &after[quote_end..];
    }

    output
}

fn slugify(text: &str) -> String {
    let mut output = String::new();
    let mut dash = false;

    for ch in text.chars() {
        if ch.is_alphanumeric() {
            output.extend(ch.to_lowercase());
            dash = false;
        } else if !dash && !output.is_empty() {
            output.push('-');
            dash = true;
        }
    }

    output.trim_end_matches('-').to_string()
}

/// `System.Collections.Generic.IList<T>` -> `IList<T>` (namespace prefixes removed everywhere).
fn short_type_display(full: &str) -> String {
    let mut output = String::new();
    let mut ident = String::new();
    let flush = |ident: &mut String, output: &mut String| {
        let short = ident.rsplit('.').next().unwrap_or(ident).to_string();
        output.push_str(&short);
        ident.clear();
    };

    for ch in full.chars() {
        if ch.is_alphanumeric() || ch == '_' || ch == '.' || ch == '`' {
            ident.push(ch);
        } else {
            flush(&mut ident, &mut output);
            output.push(if ch == '+' { '.' } else { ch });
        }
    }

    flush(&mut ident, &mut output);

    output
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn short_display() {
        assert_eq!(
            short_type_display("System.Collections.Generic.IList<T>"),
            "IList<T>"
        );
        assert_eq!(
            short_type_display(
                "System.IEquatable<System.Collections.Generic.KeyValuePair<TKey,TValue>>"
            ),
            "IEquatable<KeyValuePair<TKey,TValue>>"
        );
    }

    #[test]
    fn heading_anchors() {
        let h = add_heading_anchors(
            "<h2>A Tour of the BCL</h2><p>x</p><h2>Remarks</h2><h2>Remarks</h2>",
        );
        assert!(h.starts_with("<h2 id=\"a-tour-of-the-bcl\"><a class=\"doc-anchor\" href=\"#a-tour-of-the-bcl\">§</a>A Tour of the BCL</h2>"));
        assert!(
            h.contains("id=\"remarks\"") && h.contains("id=\"remarks-1\""),
            "ids are unique: {h}"
        );
        let toc = toc_from_headings(&h);
        assert_eq!(
            toc[0],
            (
                "#a-tour-of-the-bcl".to_string(),
                "A Tour of the BCL".to_string()
            )
        );
    }

    #[test]
    fn wrap_p_never_nests_blocks() {
        assert_eq!(wrap_p("Hello"), "<p>Hello</p>");
        assert_eq!(
            wrap_p("Intro <ul><li>x</li></ul>"),
            "<p>Intro</p><ul><li>x</li></ul>"
        );
        assert_eq!(wrap_p("<p>a</p>"), "<p>a</p>");
        assert_eq!(
            wrap_p("Text <div class=\"example-wrap\">x</div>"),
            "<p>Text</p><div class=\"example-wrap\">x</div>"
        );
        // inline text after a block gets its own paragraph; nested blocks stay intact
        assert_eq!(
            wrap_p("a<ul><li><ul><li>b</li></ul></li></ul>c"),
            "<p>a</p><ul><li><ul><li>b</li></ul></li></ul><p>c</p>"
        );
        assert_eq!(
            wrap_p("<code>x</code> and <pre>y</pre>"),
            "<p><code>x</code> and</p><pre>y</pre>"
        );
    }

    #[test]
    fn root_prefix() {
        assert_eq!(root_for("System/index.html"), "../");
        assert_eq!(
            root_for("System/Collections/Generic/class.List-1.html"),
            "../../../"
        );
    }
}

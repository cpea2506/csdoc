//! Pass 1: read every type in the framework, build the namespace tree and a
//! global link table (DocId/xref -> page URL). Pass 2 (render) re-parses each
//! type file for its full docs, so this model stays small.

use crate::ecma::{self, EcmaMember, EcmaType};
use crate::frameworks::{self, Framework};
use crate::kind::{MemberKind, TypeKind};
use anyhow::Result;
use rayon::prelude::*;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone)]
pub struct MemberEntry {
    pub name: String,
    pub kind: MemberKind,
    pub anchor: String,
}

#[derive(Debug, Clone)]
pub struct TypeEntry {
    pub docid: String,
    pub namespace: String,
    pub name: String,
    pub kind: TypeKind,
    /// Base type's full name, e.g. `System.Object`.
    pub base: Option<String>,
    /// Root-relative URL, e.g. `System/Collections/Generic/class.List-1.html`.
    pub url: String,
    /// `<summary>…</summary>` source, rendered on listing pages.
    pub summary: String,
    pub obsolete: bool,
    pub experimental: bool,
    /// Path relative to the `xml/` folder.
    pub xml_rel: String,
    pub members: Vec<MemberEntry>,
    /// Member `DocIds` that exist in the framework (re-used when rendering).
    pub member_ids: HashSet<String>,
}

#[derive(Debug, Clone, Default)]
pub struct NamespaceEntry {
    pub name: String,
    pub url: String,
    pub docs: String,
    pub types: Vec<usize>,
    pub parent: Option<String>,
    pub children: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct LinkTarget {
    pub url: String,
    /// Short display, e.g. `Add` or `List<T>`.
    pub short: String,
    /// Display with type, e.g. `List<T>.Add`.
    pub qualified: String,
    /// CSS class for the link color: `class`, `method`, `namespace`, …
    pub class: &'static str,
}

pub struct Model {
    pub moniker: String,
    pub xml_root: PathBuf,
    pub types: Vec<TypeEntry>,
    pub namespaces: BTreeMap<String, NamespaceEntry>,
    pub links: HashMap<String, LinkTarget>,
    pub by_docid: HashMap<String, usize>,
    pub missing_files: usize,
}

/// `System.Collections.Generic` -> `System/Collections/Generic`.
pub fn ns_dir(ns: &str) -> String {
    if ns.is_empty() {
        "_global".into()
    } else {
        ns.replace('.', "/")
    }
}

/// Root-relative URL of a type page.
pub fn type_url(ns: &str, docid: &str, kind: TypeKind) -> String {
    let rel = docid
        .strip_prefix(ns)
        .and_then(|s| s.strip_prefix('.'))
        .unwrap_or(docid);
    format!(
        "{}/{}.{}.html",
        ns_dir(ns),
        kind.slug(),
        rel.replace('`', "-")
    )
}

fn sanitize_anchor(name: &str) -> String {
    name.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' || c == '-' || c == '.' {
                c
            } else {
                '_'
            }
        })
        .collect()
}

/// Stable anchors for members: `method.Add`, `method.Add-1` for the 2nd overload, …
pub fn member_anchors(members: &[EcmaMember]) -> Vec<String> {
    let mut seen: HashMap<String, usize> = HashMap::new();
    members
        .iter()
        .map(|m| {
            let name = if m.kind == MemberKind::Constructor {
                "new".to_string()
            } else {
                sanitize_anchor(&m.name)
            };
            let base = format!("{}.{}", m.kind.anchor_prefix(), name);
            let n = seen.entry(base.clone()).or_insert(0);
            let anchor = if *n == 0 { base } else { format!("{base}-{n}") };
            *n += 1;
            anchor
        })
        .collect()
}

/// `List<T>` -> `List`
pub fn simple_name(name: &str) -> &str {
    let last = name.rsplit('.').next().unwrap_or(name);
    let last = if name.contains('<') {
        // nested generic: `Dictionary<TKey,TValue>.KeyCollection` -> keep the last dotted part outside <>
        let mut depth = 0;
        let mut start = 0;
        for (i, ch) in name.char_indices() {
            match ch {
                '<' => depth += 1,
                '>' => depth -= 1,
                '.' if depth == 0 => start = i + 1,
                _ => {}
            }
        }
        &name[start..]
    } else {
        last
    };
    last.split('<').next().unwrap_or(last)
}

/// Group key for overloads: strip prefix, parameter list and `~ReturnType`.
pub fn group_key(docid: &str) -> &str {
    let s = strip_docid_prefix(docid);
    let s = s.split('(').next().unwrap_or(s);
    s.split('~').next().unwrap_or(s)
}

pub fn strip_docid_prefix(text: &str) -> &str {
    if text.len() > 2 && text.as_bytes()[1] == b':' {
        &text[2..]
    } else {
        text
    }
}

fn summary_source(docs: &str) -> String {
    match (docs.find("<summary"), docs.find("</summary>")) {
        (Some(a), Some(b)) if b > a => docs[a..b + "</summary>".len()].to_string(),
        _ => String::new(),
    }
}

fn member_class(kind: MemberKind) -> &'static str {
    match kind {
        // rustdoc CSS classes
        MemberKind::Method | MemberKind::Operator | MemberKind::Constructor => "fn",
        _ => "field",
    }
}

impl Model {
    pub fn build(xml_root: &Path, framework: &Framework, ns_filter: Option<&str>) -> Result<Model> {
        let jobs: Vec<(&String, &frameworks::FrameworkType)> = framework
            .namespaces
            .iter()
            .filter(|(ns, _)| ns_filter.is_none_or(|f| glob_match(f, ns)))
            .flat_map(|(ns, types)| types.iter().map(move |t| (ns, t)))
            .collect();

        let parsed: Vec<Option<(EcmaType, String, HashSet<String>)>> = jobs
            .par_iter()
            .map(|(ns, framework_type)| {
                let rel = frameworks::type_file(ns, &framework_type.id);
                let text = std::fs::read_to_string(xml_root.join(&rel)).ok()?;
                match ecma::parse_type(&text, &framework.moniker, ns, &framework_type.members) {
                    Ok(t) => Some((t, rel, framework_type.members.clone())),
                    Err(e) => {
                        eprintln!("warning: {rel}: {e:#}");
                        None
                    }
                }
            })
            .collect();

        let missing_files = parsed.iter().filter(|p| p.is_none()).count();
        let mut types = Vec::new();
        let mut namespaces: BTreeMap<String, NamespaceEntry> = BTreeMap::new();
        let mut links = HashMap::new();
        let mut by_docid = HashMap::new();

        for (ns, _) in framework
            .namespaces
            .iter()
            .filter(|(ns, _)| ns_filter.is_none_or(|f| glob_match(f, ns)))
        {
            let docs = std::fs::read_to_string(xml_root.join(format!("ns-{ns}.xml")))
                .ok()
                .and_then(|t| ecma::parse_namespace_docs(&t).ok())
                .unwrap_or_default();
            let url = format!("{}/index.html", ns_dir(ns));
            links.insert(
                ns.clone(),
                LinkTarget {
                    url: url.clone(),
                    short: ns.clone(),
                    qualified: ns.clone(),
                    class: "mod",
                },
            );
            namespaces.insert(
                ns.clone(),
                NamespaceEntry {
                    name: ns.clone(),
                    url,
                    docs,
                    ..Default::default()
                },
            );
        }

        for (t, rel, member_ids) in parsed.into_iter().flatten() {
            let idx = types.len();
            let url = type_url(&t.namespace, &t.docid, t.kind);
            let anchors = member_anchors(&t.members);
            // Nested types are written `Outer+Inner` in ECMA names; C# writes `Outer.Inner`.
            let display = t.name.replace('+', ".");
            let type_simple = simple_name(&display).to_string();
            links.insert(
                t.docid.clone(),
                LinkTarget {
                    url: url.clone(),
                    short: display.clone(),
                    qualified: display.clone(),
                    class: t.kind.rd_class(),
                },
            );
            let mut members = Vec::with_capacity(t.members.len());
            for (m, anchor) in t.members.iter().zip(anchors) {
                let short = if m.kind == MemberKind::Constructor {
                    type_simple.clone()
                } else {
                    m.name.clone()
                };
                let target = LinkTarget {
                    url: format!("{url}#{anchor}"),
                    qualified: format!("{display}.{short}"),
                    short,
                    class: member_class(m.kind),
                };
                links
                    .entry(group_key(&m.docid).to_string())
                    .or_insert_with(|| target.clone());
                links.insert(strip_docid_prefix(&m.docid).to_string(), target);
                members.push(MemberEntry {
                    name: m.name.clone(),
                    kind: m.kind,
                    anchor,
                });
            }
            by_docid.insert(t.docid.clone(), idx);
            namespaces
                .entry(t.namespace.clone())
                .or_default()
                .types
                .push(idx);
            types.push(TypeEntry {
                summary: summary_source(&t.docs),
                docid: t.docid,
                namespace: t.namespace,
                name: display,
                kind: t.kind,
                base: t.base,
                url,
                obsolete: t.obsolete.is_some(),
                experimental: t.experimental,
                xml_rel: rel,
                members,
                member_ids,
            });
        }

        // Sort types inside namespaces by name.
        for ns in namespaces.values_mut() {
            ns.types.sort_by(|a, b| {
                types[*a]
                    .name
                    .to_lowercase()
                    .cmp(&types[*b].name.to_lowercase())
            });
        }

        // Parent = longest existing namespace that is a dotted prefix.
        let names: Vec<String> = namespaces.keys().cloned().collect();
        for name in &names {
            let mut parent = None;
            let mut cur = name.as_str();
            while let Some((p, _)) = cur.rsplit_once('.') {
                if namespaces.contains_key(p) {
                    parent = Some(p.to_string());
                    break;
                }
                cur = p;
            }
            if let Some(p) = &parent {
                namespaces.get_mut(p).unwrap().children.push(name.clone());
            }
            namespaces.get_mut(name).unwrap().parent = parent;
        }

        Ok(Model {
            moniker: framework.moniker.clone(),
            xml_root: xml_root.to_path_buf(),
            types,
            namespaces,
            links,
            by_docid,
            missing_files,
        })
    }

    /// Resolve a cref (`T:System.String`) or xref uid (`System.String.Format*`).
    pub fn resolve(&self, cref: &str) -> Option<&LinkTarget> {
        let key = normalize_xref(cref);
        let key = key.as_str();
        if let Some(t) = self.links.get(key) {
            return Some(t);
        }
        let trimmed = key.trim_end_matches('*');
        if let Some(t) = self.links.get(trimmed) {
            return Some(t);
        }
        self.links.get(group_key(trimmed))
    }

    pub fn member_count(&self) -> usize {
        self.types.iter().map(|t| t.members.len()).sum()
    }
}

/// Decode `%60`-style escapes, drop `?displayProperty=…` and the `T:` prefix.
pub fn normalize_xref(s: &str) -> String {
    let s = s.split('?').next().unwrap_or(s).trim();
    let s = strip_docid_prefix(s);
    let bytes = s.as_bytes();
    let mut output = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%'
            && index + 2 < bytes.len()
            && let Some(v) = std::str::from_utf8(&bytes[index + 1..index + 3])
                .ok()
                .and_then(|h| u8::from_str_radix(h, 16).ok())
        {
            output.push(v);
            index += 3;
            continue;
        }
        output.push(bytes[index]);
        index += 1;
    }
    String::from_utf8_lossy(&output).into_owned()
}

/// learn.microsoft.com URL for a uid we could not resolve locally.
pub fn learn_url(uid: &str) -> String {
    let key = normalize_xref(uid);
    let key = key.trim_end_matches('*');
    let key = key.split('(').next().unwrap_or(key);
    let slug = key
        .to_lowercase()
        .replace('`', "-")
        .replace("#ctor", "-ctor")
        .replace('#', "-");
    format!("https://learn.microsoft.com/dotnet/api/{slug}")
}

/// Very small glob: only a trailing `*` is supported (`System.Collections*`).
pub fn glob_match(pattern: &str, text: &str) -> bool {
    match pattern.strip_suffix('*') {
        Some(prefix) => text.starts_with(prefix),
        None => pattern == text,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn urls() {
        assert_eq!(
            type_url(
                "System.Collections.Generic",
                "System.Collections.Generic.List`1",
                TypeKind::Class
            ),
            "System/Collections/Generic/class.List-1.html"
        );
        assert_eq!(
            type_url(
                "System.Collections.Generic",
                "System.Collections.Generic.Dictionary`2.KeyCollection",
                TypeKind::Class
            ),
            "System/Collections/Generic/class.Dictionary-2.KeyCollection.html"
        );
    }

    #[test]
    fn group_keys_and_xrefs() {
        assert_eq!(
            group_key("M:System.Collections.Generic.List`1.Add(`0)"),
            "System.Collections.Generic.List`1.Add"
        );
        assert_eq!(
            group_key("M:System.Int32.op_Implicit(System.Int32)~System.Int64"),
            "System.Int32.op_Implicit"
        );
        assert_eq!(
            normalize_xref("System.Collections.Generic.List%601.Count*"),
            "System.Collections.Generic.List`1.Count*"
        );
        assert_eq!(
            normalize_xref("T:System.String?displayProperty=nameWithType"),
            "System.String"
        );
        assert_eq!(
            learn_url("M:System.Collections.Generic.List`1.#ctor"),
            "https://learn.microsoft.com/dotnet/api/system.collections.generic.list-1.-ctor"
        );
    }

    #[test]
    fn simple_names() {
        assert_eq!(simple_name("List<T>"), "List");
        assert_eq!(
            simple_name("Dictionary<TKey,TValue>.KeyCollection"),
            "KeyCollection"
        );
        assert_eq!(simple_name("String"), "String");
    }
}

//! Pass 1: read every type in the framework, then build the namespace tree and one
//! link table (`DocId` or xref -> page URL). Pass 2 (render) parses each type file
//! again for its full docs, so this model stays small.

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
    /// `DocId`s of the members that exist in the framework (reused when rendering).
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
pub fn namespace_dir(ns: &str) -> String {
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
        namespace_dir(ns),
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

/// Stable anchors for members: `method.Add`, then `method.Add-1` for the second overload, and so on.
pub fn member_anchors(members: &[EcmaMember]) -> Vec<String> {
    let mut seen: HashMap<String, usize> = HashMap::new();
    members
        .iter()
        .map(|member| {
            let name = if member.kind == MemberKind::Constructor {
                "new".to_string()
            } else {
                sanitize_anchor(&member.name)
            };
            let base = format!("{}.{}", member.kind.anchor_prefix(), name);
            let count = seen.entry(base.clone()).or_insert(0);
            let anchor = if *count == 0 {
                base
            } else {
                format!("{base}-{count}")
            };
            *count += 1;

            anchor
        })
        .collect()
}

/// `List<T>` -> `List`
pub fn simple_name(name: &str) -> &str {
    let last = name.rsplit('.').next().unwrap_or(name);
    let last = if name.contains('<') {
        // Nested generic: `Dictionary<TKey,TValue>.KeyCollection` keeps the last dotted part outside `<>`.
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

/// Key that groups overloads: the `DocId` without its prefix, parameter list and `~ReturnType`.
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
            .filter(|(namespace_name, _)| {
                ns_filter.is_none_or(|filter_pattern| glob_match(filter_pattern, namespace_name))
            })
            .flat_map(|(namespace_name, types)| {
                types
                    .iter()
                    .map(move |framework_type| (namespace_name, framework_type))
            })
            .collect();

        let parsed: Vec<Option<(EcmaType, String, HashSet<String>)>> = jobs
            .par_iter()
            .map(|(namespace_name, framework_type)| {
                let relative_path = frameworks::type_file(namespace_name, &framework_type.id);
                let text = std::fs::read_to_string(xml_root.join(&relative_path)).ok()?;

                match ecma::parse_type(
                    &text,
                    &framework.moniker,
                    namespace_name,
                    &framework_type.members,
                ) {
                    Ok(ecma_type) => {
                        Some((ecma_type, relative_path, framework_type.members.clone()))
                    }
                    Err(error) => {
                        eprintln!("warning: {relative_path}: {error:#}");
                        None
                    }
                }
            })
            .collect();

        let missing_files = parsed.iter().filter(|entry| entry.is_none()).count();
        let mut types = Vec::new();
        let mut namespaces: BTreeMap<String, NamespaceEntry> = BTreeMap::new();
        let mut links = HashMap::new();
        let mut by_docid = HashMap::new();

        for (namespace_name, _) in framework.namespaces.iter().filter(|(namespace_name, _)| {
            ns_filter.is_none_or(|filter_pattern| glob_match(filter_pattern, namespace_name))
        }) {
            let docs = std::fs::read_to_string(xml_root.join(format!("ns-{namespace_name}.xml")))
                .ok()
                .and_then(|xml| ecma::parse_namespace_docs(&xml).ok())
                .unwrap_or_default();
            let url = format!("{}/index.html", namespace_dir(namespace_name));
            links.insert(
                namespace_name.clone(),
                LinkTarget {
                    url: url.clone(),
                    short: namespace_name.clone(),
                    qualified: namespace_name.clone(),
                    class: "mod",
                },
            );
            namespaces.insert(
                namespace_name.clone(),
                NamespaceEntry {
                    name: namespace_name.clone(),
                    url,
                    docs,
                    ..Default::default()
                },
            );
        }

        for (ecma_type, relative_path, member_ids) in parsed.into_iter().flatten() {
            let type_index = types.len();
            let url = type_url(&ecma_type.namespace, &ecma_type.docid, ecma_type.kind);
            let anchors = member_anchors(&ecma_type.members);
            // Nested types are written `Outer+Inner` in ECMA names; C# writes `Outer.Inner`.
            let display = ecma_type.name.replace('+', ".");
            let type_simple = simple_name(&display).to_string();
            links.insert(
                ecma_type.docid.clone(),
                LinkTarget {
                    url: url.clone(),
                    short: display.clone(),
                    qualified: display.clone(),
                    class: ecma_type.kind.rustdoc_class(),
                },
            );
            let mut members = Vec::with_capacity(ecma_type.members.len());

            for (member, anchor) in ecma_type.members.iter().zip(anchors) {
                let short = if member.kind == MemberKind::Constructor {
                    type_simple.clone()
                } else {
                    member.name.clone()
                };
                let target = LinkTarget {
                    url: format!("{url}#{anchor}"),
                    qualified: format!("{display}.{short}"),
                    short,
                    class: member_class(member.kind),
                };
                links
                    .entry(group_key(&member.docid).to_string())
                    .or_insert_with(|| target.clone());
                links.insert(strip_docid_prefix(&member.docid).to_string(), target);
                members.push(MemberEntry {
                    name: member.name.clone(),
                    kind: member.kind,
                    anchor,
                });
            }

            by_docid.insert(ecma_type.docid.clone(), type_index);
            namespaces
                .entry(ecma_type.namespace.clone())
                .or_default()
                .types
                .push(type_index);
            types.push(TypeEntry {
                summary: summary_source(&ecma_type.docs),
                docid: ecma_type.docid,
                namespace: ecma_type.namespace,
                name: display,
                kind: ecma_type.kind,
                base: ecma_type.base,
                url,
                obsolete: ecma_type.obsolete.is_some(),
                experimental: ecma_type.experimental,
                xml_rel: relative_path,
                members,
                member_ids,
            });
        }

        // Sort the types of each namespace by name.
        for namespace_entry in namespaces.values_mut() {
            namespace_entry.types.sort_by(|left, right| {
                types[*left]
                    .name
                    .to_lowercase()
                    .cmp(&types[*right].name.to_lowercase())
            });
        }

        // The parent is the longest existing namespace that is a dotted prefix.
        let names: Vec<String> = namespaces.keys().cloned().collect();

        for name in &names {
            let mut parent = None;
            let mut current = name.as_str();

            while let Some((ancestor, _)) = current.rsplit_once('.') {
                if namespaces.contains_key(ancestor) {
                    parent = Some(ancestor.to_string());
                    break;
                }
                current = ancestor;
            }

            if let Some(ancestor) = &parent {
                namespaces
                    .get_mut(ancestor)
                    .unwrap()
                    .children
                    .push(name.clone());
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

        if let Some(target) = self.links.get(key) {
            return Some(target);
        }

        let trimmed = key.trim_end_matches('*');

        if let Some(target) = self.links.get(trimmed) {
            return Some(target);
        }

        self.links.get(group_key(trimmed))
    }

    pub fn member_count(&self) -> usize {
        self.types
            .iter()
            .map(|type_entry| type_entry.members.len())
            .sum()
    }
}

/// Decode `%60`-style escapes, drop `?displayProperty=…` and the `T:` prefix.
pub fn normalize_xref(xref: &str) -> String {
    let xref = xref.split('?').next().unwrap_or(xref).trim();
    let xref = strip_docid_prefix(xref);
    let bytes = xref.as_bytes();
    let mut output = Vec::with_capacity(bytes.len());
    let mut index = 0;

    while index < bytes.len() {
        if bytes[index] == b'%'
            && index + 2 < bytes.len()
            && let Some(decoded) = std::str::from_utf8(&bytes[index + 1..index + 3])
                .ok()
                .and_then(|hex| u8::from_str_radix(hex, 16).ok())
        {
            output.push(decoded);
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

/// Minimal glob: only a trailing `*` works (`System.Collections*`).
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

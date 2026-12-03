//! Parser for the ECMA-style XML files in `dotnet/dotnet-api-docs/xml`.
//!
//! One file describes one type: its signatures in several languages, assembly
//! info, base type, interfaces, docs, and every member. Elements may carry a
//! `FrameworkAlternate="net-8.0;net-9.0"` attribute, which restricts them to
//! those frameworks.

use crate::kind::{MemberKind, TypeKind};
use anyhow::{Context, Result};
use roxmltree::Node;
use std::collections::HashSet;

#[derive(Debug, Clone)]
pub struct EcmaType {
    /// DocId without `T:`, e.g. `System.Collections.Generic.List`1`.
    pub docid: String,
    pub namespace: String,
    /// Display name, e.g. `List<T>` or `Dictionary<TKey,TValue>.KeyCollection`.
    pub name: String,
    pub kind: TypeKind,
    pub signature: String,
    pub assembly: Option<String>,
    pub base: Option<String>,
    pub interfaces: Vec<String>,
    pub obsolete: Option<String>,
    pub experimental: bool,
    /// Text of its `[System.AttributeUsage(...)]`, if it declares one (attribute classes only).
    pub attribute_usage: Option<String>,
    /// Source text of the `<Docs>` element (re-parsed at render time).
    pub docs: String,
    pub members: Vec<EcmaMember>,
}

#[derive(Debug, Clone)]
pub struct EcmaMember {
    /// DocId with prefix, e.g. `M:System.Collections.Generic.List`1.Add(`0)`.
    pub docid: String,
    pub name: String,
    pub kind: MemberKind,
    pub signature: String,
    pub value: Option<String>,
    pub return_type: Option<String>,
    pub param_names: Vec<String>,
    pub param_types: Vec<String>,
    pub obsolete: Option<String>,
    pub experimental: bool,
    pub docs: String,
}

impl EcmaMember {
    /// Explicit interface implementations have dotted names, e.g. `System.Collections.IList.Add`.
    pub fn is_explicit_impl(&self) -> bool {
        self.name.contains('.') && !self.name.starts_with('.')
    }
}

/// True when an element applies to `moniker` (no `FrameworkAlternate` means "all").
fn in_framework(node: Node, moniker: &str) -> bool {
    match node.attribute("FrameworkAlternate") {
        None => true,
        Some(list) => list.split(';').any(|m| m.trim() == moniker),
    }
}

fn child<'a, 'i>(node: Node<'a, 'i>, tag: &str) -> Option<Node<'a, 'i>> {
    node.children().find(|n| n.has_tag_name(tag))
}

fn text_of(node: Option<Node>) -> Option<String> {
    node.and_then(|n| n.text())
        .map(|t| t.trim().to_string())
        .filter(|t| !t.is_empty())
}

/// Pick the `<X Language="lang" Value=…>` that applies to the framework.
fn signature(node: Node, tag: &str, lang: &str, moniker: &str) -> Option<String> {
    let mut fallback = None;
    for n in node
        .children()
        .filter(|n| n.has_tag_name(tag) && n.attribute("Language") == Some(lang))
    {
        let v = n.attribute("Value").map(str::to_string);
        if n.attribute("FrameworkAlternate").is_some() {
            if in_framework(n, moniker) {
                return v;
            }
        } else if fallback.is_none() {
            fallback = v;
        }
    }
    fallback
}

/// Returns (obsolete message, experimental, `AttributeUsage` text) from `<Attributes>`.
fn attributes(node: Node, moniker: &str) -> (Option<String>, bool, Option<String>) {
    let mut obsolete = None;
    let mut experimental = false;
    let mut usage = None;
    if let Some(attrs) = child(node, "Attributes") {
        for a in attrs
            .children()
            .filter(|n| n.has_tag_name("Attribute") && in_framework(*n, moniker))
        {
            let Some(name) = a
                .children()
                .find(|n| n.has_tag_name("AttributeName") && n.attribute("Language") == Some("C#"))
                .and_then(|n| n.text())
            else {
                continue;
            };
            if name.starts_with("[System.Obsolete") {
                let msg = name
                    .split_once('"')
                    .and_then(|(_, rest)| rest.split_once('"'))
                    .map(|(m, _)| m.to_string())
                    .unwrap_or_default();
                obsolete = Some(msg);
            } else if name.starts_with("[System.Diagnostics.CodeAnalysis.Experimental") {
                experimental = true;
            } else if name.starts_with("[System.AttributeUsage") {
                usage = Some(name.to_string());
            }
        }
    }
    (obsolete, experimental, usage)
}

fn docs_source(text: &str, node: Node) -> String {
    child(node, "Docs")
        .map(|d| text[d.range()].to_string())
        .unwrap_or_default()
}

/// Parse a type file. `members` is the set of member DocIds that exist in the framework;
/// members not in it are dropped.
pub fn parse_type(
    text: &str,
    moniker: &str,
    namespace: &str,
    members: &HashSet<String>,
) -> Result<EcmaType> {
    let doc = roxmltree::Document::parse_with_options(
        text,
        roxmltree::ParsingOptions {
            allow_dtd: true,
            ..Default::default()
        },
    )
    .context("parsing type XML")?;
    let root = doc.root_element();
    let name = root.attribute("Name").unwrap_or_default().to_string();
    let docid = signature(root, "TypeSignature", "DocId", moniker)
        .map(|d| d.trim_start_matches("T:").to_string())
        .unwrap_or_else(|| root.attribute("FullName").unwrap_or_default().to_string());
    let signature_cs = signature(root, "TypeSignature", "C#", moniker).unwrap_or_default();
    let base = child(root, "Base").and_then(|b| text_of(child(b, "BaseTypeName")));
    let kind = TypeKind::from_signature(&signature_cs, base.as_deref());
    let assembly = root
        .children()
        .filter(|n| n.has_tag_name("AssemblyInfo"))
        .filter_map(|n| text_of(child(n, "AssemblyName")))
        .find(|a| a != "mscorlib" && a != "netstandard");
    let interfaces = child(root, "Interfaces")
        .map(|ifs| {
            let names = |filter: bool| -> Vec<String> {
                let mut v: Vec<String> = ifs
                    .children()
                    .filter(|n| {
                        n.has_tag_name("Interface") && (!filter || in_framework(*n, moniker))
                    })
                    .filter_map(|n| text_of(child(n, "InterfaceName")))
                    .collect();
                v.sort();
                v.dedup();
                v
            };
            // Some files tag every <Interface> with a single older moniker only;
            // in that case the moniker filter would drop them all, so keep them.
            let v = names(true);
            if v.is_empty() { names(false) } else { v }
        })
        .unwrap_or_default();
    let (obsolete, experimental, attribute_usage) = attributes(root, moniker);

    let mut out_members = Vec::new();
    if let Some(ms) = child(root, "Members") {
        for m in ms.children().filter(|n| n.has_tag_name("Member")) {
            let Some(mdocid) = signature(m, "MemberSignature", "DocId", moniker) else {
                continue;
            };
            if !members.contains(&mdocid) {
                continue;
            }
            let mname = m.attribute("MemberName").unwrap_or_default().to_string();
            let mtype = text_of(child(m, "MemberType")).unwrap_or_default();
            let kind = MemberKind::from_ecma(&mtype, &mname);
            let msig =
                signature(m, "MemberSignature", "C#", moniker).unwrap_or_else(|| mname.clone());
            let return_type = child(m, "ReturnValue")
                .and_then(|r| {
                    r.children()
                        .filter(|n| n.has_tag_name("ReturnType") && in_framework(*n, moniker))
                        .find_map(|n| text_of(Some(n)))
                })
                .filter(|t| t != "System.Void");
            // Parameter count from the DocId, e.g. `M:T.M(System.Int32,System.String)` -> 2.
            let expected = mdocid
                .split_once('(')
                .map(|(_, rest)| {
                    let inner = rest.trim_end_matches(|c| c != ')').trim_end_matches(')');
                    let mut depth = 0;
                    1 + inner
                        .chars()
                        .filter(|c| {
                            match c {
                                '{' | '[' | '(' => depth += 1,
                                '}' | ']' | ')' => depth -= 1,
                                ',' if depth == 0 => return true,
                                _ => {}
                            }
                            false
                        })
                        .count()
                })
                .unwrap_or(0);
            let collect_params = |filter: bool| -> Vec<(String, String)> {
                child(m, "Parameters")
                    .map(|ps| {
                        ps.children()
                            .filter(|n| {
                                n.has_tag_name("Parameter")
                                    && (!filter || in_framework(*n, moniker))
                            })
                            .filter_map(|n| {
                                Some((
                                    n.attribute("Name")?.to_string(),
                                    n.attribute("Type")?.to_string(),
                                ))
                            })
                            .collect()
                    })
                    .unwrap_or_default()
            };
            let mut params = collect_params(true);
            if params.len() != expected {
                // Same quirk as <Interfaces>: parameters tagged for older frameworks only.
                let all = collect_params(false);
                if all.len() == expected {
                    params = all;
                }
            }
            let (param_names, param_types) = params.into_iter().unzip();
            let (mobs, mexp, _) = attributes(m, moniker);
            out_members.push(EcmaMember {
                docid: mdocid,
                name: mname,
                kind,
                signature: msig,
                value: text_of(child(m, "MemberValue")),
                return_type,
                param_names,
                param_types,
                obsolete: mobs,
                experimental: mexp,
                docs: docs_source(text, m),
            });
        }
    }

    Ok(EcmaType {
        docid,
        namespace: namespace.to_string(),
        name,
        kind,
        signature: signature_cs,
        assembly,
        base,
        interfaces,
        obsolete,
        experimental,
        attribute_usage,
        docs: docs_source(text, root),
        members: out_members,
    })
}

/// Namespace docs from `xml/ns-<Namespace>.xml`: returns the `<Docs>` source text.
pub fn parse_namespace_docs(text: &str) -> Result<String> {
    let doc = roxmltree::Document::parse(text).context("parsing namespace XML")?;
    Ok(docs_source(text, doc.root_element()))
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIST: &str = include_str!("../tests/fixtures/List_1.xml");

    fn members() -> HashSet<String> {
        [
            "M:System.Collections.Generic.List`1.Add(`0)",
            "P:System.Collections.Generic.List`1.Count",
            "M:System.Collections.Generic.List`1.#ctor",
        ]
        .into_iter()
        .map(String::from)
        .collect()
    }

    #[test]
    fn parses_list_fixture() {
        let t = parse_type(LIST, "net-10.0", "System.Collections.Generic", &members()).unwrap();
        assert_eq!(t.docid, "System.Collections.Generic.List`1");
        assert_eq!(t.name, "List<T>");
        assert_eq!(t.kind, TypeKind::Class);
        assert_eq!(t.assembly.as_deref(), Some("System.Collections"));
        assert_eq!(t.base.as_deref(), Some("System.Object"));
        assert!(t.signature.starts_with("public class List<T>"));
        assert!(t.docs.starts_with("<Docs>"));
        // Only members present in the framework set survive.
        assert_eq!(t.members.len(), 3);
        let add = t.members.iter().find(|m| m.name == "Add").unwrap();
        assert_eq!(add.kind, MemberKind::Method);
        assert_eq!(add.signature, "public void Add (T item);");
        assert_eq!(add.param_types, vec!["T"]);
        assert!(add.return_type.is_none());
    }

    #[test]
    fn framework_alternate_filter() {
        let xml = r#"<Interfaces><Interface FrameworkAlternate="net-8.0;net-9.0"><InterfaceName>A</InterfaceName></Interface><Interface><InterfaceName>B</InterfaceName></Interface></Interfaces>"#;
        let doc = roxmltree::Document::parse(xml).unwrap();
        let kept: Vec<_> = doc
            .root_element()
            .children()
            .filter(|n| in_framework(*n, "net-10.0"))
            .filter_map(|n| text_of(child(n, "InterfaceName")))
            .collect();
        assert_eq!(kept, vec!["B"]);
    }
}
